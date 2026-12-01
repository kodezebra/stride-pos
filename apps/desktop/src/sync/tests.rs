//! End-to-end tests for the headless sync core.
//!
//! These use real SQLite files rather than sockets: the interesting failures
//! are in what is allowed to be written, not in the HTTP framing (which
//! `lan-http` tests separately). Two or three stores joined by direct calls are
//! the same protocol with the wire removed.

use std::path::PathBuf;

use super::ingest::ingest_sales;
use super::protocol::{
    CatalogSnapshot, PROTOCOL, PriceBreakDto, PullResponse, PushRequest, SaleDto,
};
use super::worker::{PeerCursor, PeerLink, sync_once};
use crate::db::{self, SaleLine, SaleTerms, StockKind};

/// A migrated database that deletes itself when the test ends.
struct Fixture {
    store: storage::Store,
    path: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("pos-sync-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut store = storage::Store::open(&path).expect("open database");
        store.migrate(db::MIGRATIONS).expect("migrate");
        Self { store, path }
    }

    fn db(&self) -> &storage::Store {
        &self.store
    }

    fn db_mut(&mut self) -> &mut storage::Store {
        &mut self.store
    }

    fn scalar<T: rusqlite::types::FromSql>(&self, sql: &str) -> T {
        self.store
            .conn()
            .query_row(sql, [], |row| row.get(0))
            .expect("scalar")
    }

    fn execute(&self, sql: &str) {
        self.store.conn().execute(sql, []).expect("execute");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A catalog with one tracked product that a sale can name.
fn seed_catalog(fixture: &Fixture) {
    fixture.execute("INSERT INTO categories (id, name, sort_order) VALUES (1, 'Drinks', 0)");
    fixture.execute(
        "INSERT INTO products
             (id, name, price_minor, category, category_id, barcode, tracked)
         VALUES (10, 'Tea', 500, 'Drinks', 1, '5901234123457', 1)",
    );
    db::set_currency(
        fixture.db(),
        money::tender_from_code("UGX").expect("UGX is a tender"),
    )
    .expect("set currency");
}

fn record_tea(store: &storage::Store) -> db::RecordedSale {
    db::record_sale(
        store,
        &[SaleLine {
            product_id: Some(10),
            name: "Tea".to_owned(),
            qty: 2,
            unit_minor: 500,
            unit_factor: 1,
            unit_label: None,
        }],
        &SaleTerms {
            rounding_minor: 0,
            tax_minor: 0,
            tendered_minor: 1_000,
            user_id: None,
            shift_uid: None,
            ..SaleTerms::default()
        },
    )
    .expect("record sale")
}

fn pulled(store: &storage::Store) -> SaleDto {
    let (sales, _, _) = db::pull_sales(store, 0, 100).expect("pull");
    assert_eq!(sales.len(), 1, "the fixture records exactly one sale");
    sales.into_iter().next().expect("one sale")
}

fn offer(sales: Vec<SaleDto>) -> PushRequest {
    PushRequest {
        protocol: PROTOCOL,
        sales,
    }
}

#[test]
fn a_sale_moves_to_a_peer_and_a_replay_does_nothing() {
    let a = Fixture::new("idempotent-a");
    let b = Fixture::new("idempotent-b");
    seed_catalog(&a);
    seed_catalog(&b);
    record_tea(a.db());

    let sale = pulled(a.db());
    let request = offer(vec![sale.clone()]);

    let first = ingest_sales(b.db(), &request).expect("first ingest");
    assert_eq!(first.accepted, vec![sale.uid.clone()]);
    assert!(first.rejected.is_empty());

    let second = ingest_sales(b.db(), &request).expect("second ingest");
    assert_eq!(
        second.accepted,
        vec![sale.uid.clone()],
        "a replayed uid is acknowledged, not refused"
    );
    assert!(second.rejected.is_empty());

    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM sales"), 1);
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM sale_lines"), 1);
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM payments"), 1);
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM stock_movements"),
        1,
        "the ledger is written once, from the lines"
    );
}

/// A credit sale can be paid off after it was first pushed. The later payment
/// rides with the sale's next pull and must appear on the peer exactly once.
#[test]
fn a_later_credit_payment_reaches_a_peer_that_already_has_the_sale() {
    let a = Fixture::new("credit-sync-a");
    let b = Fixture::new("credit-sync-b");
    seed_catalog(&a);
    seed_catalog(&b);
    let customer = db::save_customer_with_limit(a.db(), None, "Mama Njeri", None, 0, 1_000_000)
        .expect("customer a");
    db::save_customer_with_limit(b.db(), None, "Mama Njeri", None, 0, 1_000_000)
        .expect("customer b");

    let sale = db::record_sale(
        a.db(),
        &[SaleLine {
            product_id: Some(10),
            name: "Tea".to_owned(),
            qty: 2,
            unit_minor: 500,
            unit_factor: 1,
            unit_label: None,
        }],
        &SaleTerms {
            is_on_credit: true,
            customer_id: Some(customer),
            customer_name: Some("Mama Njeri"),
            ..SaleTerms::default()
        },
    )
    .expect("credit sale");

    let first = pulled(a.db());
    ingest_sales(b.db(), &offer(vec![first])).expect("first ingest");
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM payments"), 0);

    db::record_credit_payment(
        a.db(),
        &db::CreditPayment {
            sale_id: sale.id,
            method: "cash",
            amount_minor: 400,
            tendered_minor: 400,
            reference: None,
            shift_uid: Some("shift-a"),
            user_id: Some("alice"),
        },
    )
    .expect("later payment");

    let second = pulled(a.db());
    ingest_sales(b.db(), &offer(vec![second])).expect("second ingest");
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM payments"),
        1,
        "the peer learns about the payment"
    );
    assert_eq!(
        b.scalar::<i64>("SELECT SUM(amount_minor) FROM payments"),
        400
    );
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM payments WHERE shift_uid = 'shift-a'"),
        1,
        "the payment keeps its own drawer attribution"
    );

    // A replay must not double-count it.
    ingest_sales(b.db(), &offer(vec![pulled(a.db())])).expect("replay");
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM payments"), 1);
}

/// A pack crosses the wire as what it is: the factor is kept for the slip,
/// and the receiving ledger moves a pack's worth of tablets, not one.
#[test]
fn a_pack_sale_carries_its_factor_and_moves_a_pack() {
    let a = Fixture::new("pack-a");
    let b = Fixture::new("pack-b");
    seed_catalog(&a);
    seed_catalog(&b);
    db::record_sale(
        a.db(),
        &[SaleLine {
            product_id: Some(10),
            name: "Tea".to_owned(),
            qty: 2,
            unit_minor: 28_000,
            unit_factor: 100,
            unit_label: Some("pack of 100".to_owned()),
        }],
        &SaleTerms {
            rounding_minor: 0,
            tax_minor: 0,
            tendered_minor: 56_000,
            user_id: None,
            shift_uid: None,
            ..SaleTerms::default()
        },
    )
    .expect("record a pack sale");

    let sale = pulled(a.db());
    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.rejected.len(), 0, "{:?}", response.rejected);

    assert_eq!(b.scalar::<i64>("SELECT unit_factor FROM sale_lines"), 100);
    assert_eq!(
        b.scalar::<String>("SELECT unit_label FROM sale_lines"),
        "pack of 100"
    );
    assert_eq!(
        b.scalar::<i64>("SELECT delta FROM stock_movements"),
        -200,
        "two packs of a hundred"
    );
}

#[test]
fn a_relayed_sale_keeps_its_origin_device() {
    let a = Fixture::new("relay-a");
    let b = Fixture::new("relay-b");
    let c = Fixture::new("relay-c");
    seed_catalog(&a);
    seed_catalog(&b);
    seed_catalog(&c);
    record_tea(a.db());

    let origin = db::ensure_device_id(a.db()).expect("origin device");
    let sale = pulled(a.db());
    ingest_sales(b.db(), &offer(vec![sale])).expect("a to b");

    // B offers the sale on its own change feed. It is B's row, but not B's sale.
    let relayed = pulled(b.db());
    ingest_sales(c.db(), &offer(vec![relayed])).expect("b to c");

    let stamped: String = c
        .db()
        .conn()
        .query_row("SELECT origin_device FROM sales", [], |row| row.get(0))
        .expect("origin");
    assert_eq!(stamped, origin, "C must still say where the sale happened");
    assert_ne!(stamped, db::ensure_device_id(c.db()).expect("c's device"));
}

#[test]
fn a_synced_sale_keeps_the_number_it_was_printed_with() {
    let a = Fixture::new("receipt-a");
    let b = Fixture::new("receipt-b");
    seed_catalog(&a);
    seed_catalog(&b);
    record_tea(a.db());

    let sale = pulled(a.db());
    let printed = sale.receipt_no.clone().expect("A numbers its sales");
    ingest_sales(b.db(), &offer(vec![sale])).expect("a to b");

    // B's own counter must not be touched: it did not sell anything, so its
    // next sale is still number one. The relayed slip keeps A's number.
    let stored: Option<String> = b
        .db()
        .conn()
        .query_row("SELECT receipt_no FROM sales", [], |row| row.get(0))
        .expect("stored number");
    assert_eq!(stored.as_deref(), Some(printed.as_str()));

    let relayed = pulled(b.db());
    assert_eq!(relayed.receipt_no.as_deref(), Some(printed.as_str()));

    record_tea(b.db());
    let own: String = b
        .db()
        .conn()
        .query_row(
            "SELECT receipt_no FROM sales ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("B's own sale");
    assert_ne!(own, printed, "B does not reuse A's number");
    assert!(own.ends_with("-001"), "B's counter starts at one: {own}");
    assert_eq!(
        own.split('-').next().map(str::len),
        Some(4),
        "four characters of B's device: {own}"
    );
}

#[test]
fn a_tampered_total_is_refused_and_kept_for_inspection() {
    let a = Fixture::new("bad-total-a");
    let b = Fixture::new("bad-total-b");
    seed_catalog(&a);
    seed_catalog(&b);
    record_tea(a.db());

    let mut sale = pulled(a.db());
    sale.total_minor += 1;

    let response = ingest_sales(b.db(), &offer(vec![sale.clone()])).expect("ingest");
    assert!(response.accepted.is_empty());
    assert_eq!(response.rejected.len(), 1);
    assert_eq!(response.rejected[0].uid, sale.uid);
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM sales"), 0);
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM sync_rejects"),
        1,
        "the operator can see what was refused"
    );
}

#[test]
fn a_tampered_payment_is_refused() {
    let a = Fixture::new("bad-payment-a");
    let b = Fixture::new("bad-payment-b");
    seed_catalog(&a);
    seed_catalog(&b);
    record_tea(a.db());

    let mut sale = pulled(a.db());
    let payment = &mut sale.payments[0];
    payment.amount_minor -= 100;
    payment.tendered_minor -= 100;

    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.rejected.len(), 1);
    assert!(response.rejected[0].reason.contains("sum"));
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM sales"), 0);
}

#[test]
fn a_tampered_stock_delta_is_refused() {
    let a = Fixture::new("bad-delta-a");
    let b = Fixture::new("bad-delta-b");
    seed_catalog(&a);
    seed_catalog(&b);
    record_tea(a.db());

    let mut sale = pulled(a.db());
    sale.movements[0].delta += 1;

    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.rejected.len(), 1);
    assert!(response.rejected[0].reason.contains("movement"));
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM sales"), 0);
}

#[test]
fn the_cursor_pages_through_the_feed_and_stops() {
    let fixture = Fixture::new("paging");
    seed_catalog(&fixture);
    for _ in 0..3 {
        record_tea(fixture.db());
    }

    let (first, next, more) = db::pull_sales(fixture.db(), 0, 2).expect("page one");
    assert_eq!(first.len(), 2);
    assert!(more, "the seller stopped at the limit");
    assert!(next > 0);

    let (second, second_next, more) = db::pull_sales(fixture.db(), next, 2).expect("page two");
    assert_eq!(second.len(), 1);
    assert!(!more);
    assert!(second_next > next);

    let (third, third_next, more) =
        db::pull_sales(fixture.db(), second_next, 2).expect("page three");
    assert!(third.is_empty());
    assert!(!more);
    assert_eq!(third_next, second_next, "an empty page does not move");
}

#[test]
fn an_unknown_product_keeps_the_receipt_but_loses_the_link() {
    let a = Fixture::new("unknown-product-a");
    let b = Fixture::new("unknown-product-b");
    seed_catalog(&a);
    seed_catalog(&b);
    record_tea(a.db());

    let mut sale = pulled(a.db());
    sale.lines[0].product_id = Some(999_999);
    sale.movements.clear();

    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.accepted.len(), 1);
    assert!(response.rejected.is_empty());
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM sales"), 1);
    let linked: Option<i64> = b
        .db()
        .conn()
        .query_row("SELECT product_id FROM sale_lines", [], |row| row.get(0))
        .expect("line");
    assert_eq!(
        linked, None,
        "the sale is true; the shelf is not its authority"
    );
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM stock_movements"), 0);
}

#[test]
fn a_phone_clock_in_the_past_is_repaired() {
    let a = Fixture::new("clock-past-a");
    let b = Fixture::new("clock-past-b");
    seed_catalog(&a);
    seed_catalog(&b);
    record_tea(a.db());

    let mut sale = pulled(a.db());
    sale.occurred_at = "2019-01-01T00:00:00.000Z".to_owned();

    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.accepted.len(), 1);

    let (created_at, skew): (String, i64) = b
        .db()
        .conn()
        .query_row("SELECT created_at, clock_skew FROM sales", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("sale");
    let today: String = b
        .db()
        .conn()
        .query_row("SELECT date('now')", [], |row| row.get(0))
        .expect("today");
    assert!(created_at.starts_with(&today), "dated today, not 2019");
    assert_eq!(skew, 1, "the origin's clock is recorded as untrusted");
}

#[test]
fn a_reasonable_origin_time_is_kept() {
    let a = Fixture::new("clock-ok-a");
    let b = Fixture::new("clock-ok-b");
    seed_catalog(&a);
    seed_catalog(&b);
    record_tea(a.db());

    let mut sale = pulled(a.db());
    let now: String = a
        .db()
        .conn()
        .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |row| {
            row.get(0)
        })
        .expect("now");
    sale.occurred_at = now.clone();

    ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");

    let (created_at, skew): (String, i64) = b
        .db()
        .conn()
        .query_row("SELECT created_at, clock_skew FROM sales", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("sale");
    let canonical: String = b
        .db()
        .conn()
        .query_row("SELECT datetime(?1)", [&now], |row| row.get(0))
        .expect("canonical");
    assert_eq!(created_at, canonical);
    assert_eq!(skew, 0);
}

#[test]
fn a_catalog_snapshot_upserts_and_archives_without_losing_history() {
    let a = Fixture::new("catalog-a");
    let b = Fixture::new("catalog-b");
    seed_catalog(&a);
    a.execute(
        "INSERT INTO products
             (id, name, price_minor, category, category_id, tracked, sku)
         VALUES (20, 'Coffee', 700, 'Drinks', 1, 1, 'COFF-200')",
    );

    let first = db::catalog_snapshot(a.db(), 0).expect("snapshot");
    assert_eq!(first.currency, "UGX");
    assert_eq!(first.products.len(), 2);
    db::apply_catalog_snapshot(b.db(), &first).expect("apply");

    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM products"), 2);
    assert_eq!(
        b.scalar::<String>("SELECT value FROM meta WHERE key = 'currency'"),
        "UGX"
    );
    assert_eq!(
        b.scalar::<String>("SELECT sku FROM products WHERE id = 20"),
        "COFF-200",
        "the shop code reaches the replica with the product"
    );

    db::record_stock_movement(b.db(), 20, 10, StockKind::Receive, "delivery", None, None)
        .expect("receive coffee");

    db::delete_product(a.db(), 20).expect("archive coffee");
    let second = db::catalog_snapshot(a.db(), 0).expect("second snapshot");
    assert!(
        second.version > first.version,
        "archiving a product is a catalog change"
    );
    db::apply_catalog_snapshot(b.db(), &second).expect("re-apply");

    assert_eq!(
        b.scalar::<i64>("SELECT archived FROM products WHERE id = 20"),
        1,
        "the owner's archive reached the replica"
    );
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM stock_movements WHERE product_id = 20"),
        1,
        "an archive is not a delete"
    );
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM products"),
        2,
        "the row survives for history"
    );
    let live: Vec<i64> = db::products(b.db()).into_iter().map(|p| p.id).collect();
    assert_eq!(live, vec![10], "the shop no longer lists coffee");
}

#[test]
fn a_catalog_snapshot_carries_the_price_ladder_and_removes_a_dropped_rung() {
    let a = Fixture::new("ladder-a");
    let b = Fixture::new("ladder-b");
    seed_catalog(&a);
    a.execute(
        "INSERT INTO price_breaks (product_id, min_qty, price_minor)
         VALUES (10, 10, 400), (10, 50, 350)",
    );

    let first = db::catalog_snapshot(a.db(), 0).expect("snapshot");
    let tea = first
        .products
        .iter()
        .find(|product| product.id == 10)
        .expect("tea");
    assert_eq!(
        tea.price_breaks,
        vec![
            PriceBreakDto {
                min_qty: 10,
                price_minor: 400
            },
            PriceBreakDto {
                min_qty: 50,
                price_minor: 350
            },
        ]
    );
    db::apply_catalog_snapshot(b.db(), &first).expect("apply");
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM price_breaks"), 2);

    // A rung the owner deleted is gone here too: the replica holds the
    // ladder, it does not accumulate one.
    a.execute("DELETE FROM price_breaks WHERE product_id = 10 AND min_qty = 50");
    let second = db::catalog_snapshot(a.db(), 0).expect("second snapshot");
    db::apply_catalog_snapshot(b.db(), &second).expect("re-apply");
    let qty: i64 = b.scalar("SELECT min_qty FROM price_breaks WHERE product_id = 10");
    assert_eq!(qty, 10);

    // Clearing the ladder is the ordinary way to stop offering one.
    a.execute("DELETE FROM price_breaks WHERE product_id = 10");
    let third = db::catalog_snapshot(a.db(), 0).expect("third snapshot");
    db::apply_catalog_snapshot(b.db(), &third).expect("re-apply");
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM price_breaks"), 0);
}

#[test]
fn a_catalog_snapshot_cannot_climb_its_ladder() {
    let a = Fixture::new("ladder-climb-a");
    let b = Fixture::new("ladder-climb-b");
    seed_catalog(&a);
    a.execute("INSERT INTO price_breaks (product_id, min_qty, price_minor) VALUES (10, 10, 400)");

    // Hand-built rather than snapped, because a ladder that climbs is exactly
    // what the snapshot reader has to refuse: ten units may not cost more
    // than the shelf price.
    let mut snapshot = db::catalog_snapshot(a.db(), 0).expect("snapshot");
    snapshot
        .products
        .iter_mut()
        .find(|product| product.id == 10)
        .expect("tea")
        .price_breaks = vec![PriceBreakDto {
        min_qty: 10,
        price_minor: 600,
    }];

    let error = db::apply_catalog_snapshot(b.db(), &snapshot).expect_err("must refuse");
    let message = format!("{error:#}");
    assert!(message.contains("cannot be above"), "{message}");
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM products"),
        0,
        "nothing was applied"
    );
}

#[test]
fn a_catalog_snapshot_cannot_renumber_an_existing_currency() {
    let a = Fixture::new("catalog-currency-a");
    let b = Fixture::new("catalog-currency-b");
    seed_catalog(&a);
    db::set_currency(
        b.db(),
        money::tender_from_code("KES").expect("KES is a tender"),
    )
    .expect("set currency");

    let snapshot = db::catalog_snapshot(a.db(), 0).expect("snapshot");
    let error = db::apply_catalog_snapshot(b.db(), &snapshot).expect_err("must refuse");
    assert!(error.to_string().contains("prices in"), "{error}");
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM products"),
        0,
        "nothing was applied"
    );
}

#[test]
fn the_worker_applies_the_catalog_before_the_sales() {
    let a = Fixture::new("worker-a");
    let mut b = Fixture::new("worker-b");
    seed_catalog(&a);
    record_tea(a.db());

    let snapshot = db::catalog_snapshot(a.db(), 0).expect("snapshot");
    let sale = pulled(a.db());
    let peer = FakePeer {
        page: PullResponse {
            protocol: PROTOCOL,
            device_id: db::ensure_device_id(a.db()).expect("device"),
            device_name: "A".to_owned(),
            catalog_owner: true,
            catalog_version: snapshot.version,
            next_seq: 1,
            has_more: false,
            sales: vec![sale],
            server_time: "2026-01-01T00:00:00.000Z".to_owned(),
        },
        catalog: snapshot.clone(),
    };

    let mut cursor = PeerCursor::default();
    sync_once(b.db_mut(), &peer, &mut cursor).expect("sync");

    assert_eq!(cursor.since_seq, 1);
    assert_eq!(cursor.catalog_version, snapshot.version);
    let linked: Option<i64> = b
        .db()
        .conn()
        .query_row("SELECT product_id FROM sale_lines", [], |row| row.get(0))
        .expect("line");
    assert_eq!(
        linked,
        Some(10),
        "the catalog was in place before the sale was applied"
    );
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM stock_movements"), 1);
}

#[test]
fn the_worker_refuses_a_peer_that_never_advances_the_cursor() {
    let a = Fixture::new("stuck-a");
    let mut b = Fixture::new("stuck-b");
    seed_catalog(&a);
    record_tea(a.db());

    let snapshot = db::catalog_snapshot(a.db(), 0).expect("snapshot");
    let page = PullResponse {
        protocol: PROTOCOL,
        device_id: "peer".to_owned(),
        device_name: "A".to_owned(),
        catalog_owner: true,
        catalog_version: snapshot.version,
        next_seq: 0,
        has_more: true,
        sales: Vec::new(),
        server_time: "2026-01-01T00:00:00.000Z".to_owned(),
    };
    let peer = FakePeer {
        page,
        catalog: snapshot,
    };

    let error = sync_once(b.db_mut(), &peer, &mut PeerCursor::default())
        .expect_err("must not spin forever");
    assert!(error.to_string().contains("advance"), "{error}");
}

struct FakePeer {
    page: PullResponse,
    catalog: CatalogSnapshot,
}

impl PeerLink for FakePeer {
    fn pull(
        &self,
        _since_seq: i64,
        _limit: usize,
        _catalog_version: i64,
    ) -> anyhow::Result<PullResponse> {
        Ok(self.page.clone())
    }

    fn catalog(&self) -> anyhow::Result<CatalogSnapshot> {
        Ok(self.catalog.clone())
    }
}

/// A discounted sale crosses as a fact about the whole basket: the net total,
/// the rate it was taken at, the mode, and the name the slip printed.
#[test]
fn a_discounted_sale_carries_its_customer_and_rate_to_a_peer() {
    let a = Fixture::new("discount-a");
    let b = Fixture::new("discount-b");
    seed_catalog(&a);
    seed_catalog(&b);
    let njeri = db::save_customer_with_limit(a.db(), None, "Mama Njeri", None, 500, 1_000_000)
        .expect("customer");

    // The customer travels with the catalog, so the peer knows the row before
    // the sale that points at it arrives.
    let snapshot = db::catalog_snapshot(a.db(), 0).expect("snapshot");
    db::apply_catalog_snapshot(b.db(), &snapshot).expect("apply");

    db::record_sale(
        a.db(),
        &[SaleLine {
            product_id: Some(10),
            name: "Tea".to_owned(),
            qty: 2,
            unit_minor: 500,
            unit_factor: 1,
            unit_label: None,
        }],
        &SaleTerms {
            tendered_minor: 950,
            discount_minor: 50,
            discount_bp: 500,
            customer_id: Some(njeri),
            customer_name: Some("Mama Njeri"),
            ..SaleTerms::default()
        },
    )
    .expect("record");

    let sale = pulled(a.db());
    assert_eq!(sale.total_minor, 950, "the net crosses, not the gross");
    assert_eq!(sale.discount_minor, 50);
    assert_eq!(sale.discount_bp, 500);
    assert_eq!(sale.price_mode, "retail");

    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert!(response.rejected.is_empty(), "{:?}", response.rejected);

    assert_eq!(b.scalar::<i64>("SELECT total_minor FROM sales"), 950);
    assert_eq!(b.scalar::<i64>("SELECT discount_minor FROM sales"), 50);
    assert_eq!(b.scalar::<i64>("SELECT discount_bp FROM sales"), 500);
    assert_eq!(
        b.scalar::<String>("SELECT customer_name FROM sales"),
        "Mama Njeri"
    );
    assert_eq!(
        b.scalar::<i64>("SELECT customer_id FROM sales"),
        njeri,
        "the name resolves to the row the catalog carried"
    );
}

/// A peer that never saw the customer still keeps the name the slip printed;
/// it just cannot point the sale at a row it does not have.
#[test]
fn a_sale_for_an_unknown_customer_keeps_the_name_and_drops_the_link() {
    let a = Fixture::new("unknown-customer-a");
    let b = Fixture::new("unknown-customer-b");
    seed_catalog(&a);
    seed_catalog(&b);
    let njeri = db::save_customer_with_limit(a.db(), None, "Mama Njeri", None, 500, 1_000_000)
        .expect("customer");

    db::record_sale(
        a.db(),
        &[SaleLine {
            product_id: Some(10),
            name: "Tea".to_owned(),
            qty: 2,
            unit_minor: 500,
            unit_factor: 1,
            unit_label: None,
        }],
        &SaleTerms {
            tendered_minor: 950,
            discount_minor: 50,
            discount_bp: 500,
            customer_id: Some(njeri),
            customer_name: Some("Mama Njeri"),
            ..SaleTerms::default()
        },
    )
    .expect("record");

    let sale = pulled(a.db());
    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert!(response.rejected.is_empty(), "{:?}", response.rejected);

    assert_eq!(
        b.scalar::<Option<i64>>("SELECT customer_id FROM sales"),
        None,
        "a dangling id would break the foreign key"
    );
    assert_eq!(
        b.scalar::<String>("SELECT customer_name FROM sales"),
        "Mama Njeri",
        "the receipt still names who bought it"
    );
}

/// The discount is checked against the lines, not trusted: a total that
/// ignores it is a sale that reconciles with nothing.
#[test]
fn a_sale_whose_total_ignores_the_discount_is_refused() {
    let a = Fixture::new("discount-tamper-a");
    let b = Fixture::new("discount-tamper-b");
    seed_catalog(&a);
    seed_catalog(&b);
    db::record_sale(
        a.db(),
        &[SaleLine {
            product_id: Some(10),
            name: "Tea".to_owned(),
            qty: 2,
            unit_minor: 500,
            unit_factor: 1,
            unit_label: None,
        }],
        &SaleTerms {
            tendered_minor: 950,
            discount_minor: 50,
            discount_bp: 500,
            ..SaleTerms::default()
        },
    )
    .expect("record");

    let mut sale = pulled(a.db());
    sale.total_minor = 1_000;
    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.rejected.len(), 1, "the gross is not the net");
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM sales"), 0);

    let mut sale = pulled(a.db());
    sale.discount_minor = 1_001;
    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.rejected.len(), 1, "a discount above the basket");

    let mut sale = pulled(a.db());
    sale.discount_bp = 10_001;
    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.rejected.len(), 1, "a rate above 100%");

    let mut sale = pulled(a.db());
    sale.price_mode = "free".to_owned();
    let response = ingest_sales(b.db(), &offer(vec![sale])).expect("ingest");
    assert_eq!(response.rejected.len(), 1, "a mode the till cannot price");
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM sales"), 0);
}

/// Customers are catalog, not a till's private list: a peer learns the rate,
/// and learns when a customer is archived. A rename onto a vacated name has to
/// land, which is why the archive is applied before the live rows.
#[test]
fn a_catalog_snapshot_carries_customers_and_archives_the_missing() {
    let a = Fixture::new("customers-a");
    let b = Fixture::new("customers-b");
    seed_catalog(&a);
    seed_catalog(&b);
    let njeri = db::save_customer_with_limit(
        a.db(),
        None,
        "Mama Njeri",
        Some("0700 000 000"),
        500,
        1_000_000,
    )
    .expect("add njeri");
    let otieno = db::save_customer_with_limit(a.db(), None, "Otieno", None, 0, 1_000_000)
        .expect("add otieno");

    let first = db::catalog_snapshot(a.db(), 0).expect("snapshot");
    db::apply_catalog_snapshot(b.db(), &first).expect("apply");
    assert_eq!(b.scalar::<i64>("SELECT COUNT(*) FROM customers"), 2);
    assert_eq!(
        b.scalar::<i64>("SELECT discount_bp FROM customers WHERE name = 'Mama Njeri'"),
        500
    );

    // Njeri leaves and Otieno takes her name: the snapshot carries both facts,
    // and the archive-first order is what lets the rename land.
    db::archive_customer(a.db(), njeri).expect("archive");
    db::save_customer_with_limit(a.db(), Some(otieno), "Mama Njeri", None, 0, 1_000_000)
        .expect("rename");

    let second = db::catalog_snapshot(a.db(), 0).expect("second snapshot");
    db::apply_catalog_snapshot(b.db(), &second).expect("apply the rename");

    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM customers WHERE archived = 0"),
        1
    );
    assert_eq!(
        b.scalar::<i64>("SELECT COUNT(*) FROM customers WHERE archived = 1"),
        1,
        "the archived row is kept, not deleted"
    );
    assert_eq!(
        b.scalar::<i64>("SELECT id FROM customers WHERE archived = 0"),
        otieno
    );
}
