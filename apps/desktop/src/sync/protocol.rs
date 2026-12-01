//! The wire format between two tills, and between a phone and a till.
//!
//! This module is deliberately just data: no SQL, no database handle, no policy
//! beyond the protocol number. The same shapes are read by the seller and the
//! buyer, so a field can never mean one thing in a pull response and another in
//! an ingest transaction.
//!
//! Amounts are minor units and timestamps are strings in the database's UTC
//! form. A peer never sends a database rowid as identity: `sales.uid`,
//! `sale_lines.uid`, `payments.uid` and `stock_movements.uid` are the portable
//! ids, and the receiver's integers stay local.

use serde::{Deserialize, Serialize};

/// The default for every "how many units" field that predates packs.
fn one() -> i64 {
    1
}

/// The default label for a product that never named its base unit.
fn unit_label() -> String {
    "unit".to_owned()
}

/// The default pricing mode: a sale rung up before wholesale existed, and the
/// mode every walk-in customer buys at.
fn retail_mode() -> String {
    "retail".to_owned()
}

/// Bumped when a shape changes in a way an older peer cannot read.
///
/// 2: `sales.total_minor` is the net charged amount, with the basket discount
/// carried beside it. A peer that still reads `total_minor` as the line sum
/// would disagree with the till about every discounted sale, so the two
/// versions do not exchange sales.
pub const PROTOCOL: i64 = 2;

/// One sale, with the lines, payments and stock movements that belong to it.
///
/// A relayed sale keeps the original `origin_device`: B may pass A's sale on to
/// C, and C must still be able to say where it happened. The receiving till
/// stamps its own local `change_seq`; that cursor never travels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SaleDto {
    pub uid: String,
    pub origin_device: String,
    /// `1` for a sale rung up without the desktop, otherwise `0`.
    pub is_offline: i64,
    /// When the sale happened at its origin, as the origin's clock saw it.
    pub occurred_at: String,
    #[serde(default)]
    pub user_id: Option<String>,
    /// The net charged amount: the line sum less `discount_minor`.
    pub total_minor: i64,
    /// The basket discount in money. Absent from a peer that never applied
    /// one, which is exactly the default.
    #[serde(default)]
    pub discount_minor: i64,
    /// The rate the discount was taken at, in basis points.
    #[serde(default)]
    pub discount_bp: i64,
    /// `retail` or `wholesale`. A wholesale basket is not a retail basket with
    /// a zero discount, so the mode travels even when the rate is zero.
    #[serde(default = "retail_mode")]
    pub price_mode: String,
    /// The customer's name at the time of sale, when one was attached.
    #[serde(default)]
    pub customer_name: Option<String>,
    /// The customer row, when the origin still had it. A peer that has never
    /// seen the customer keeps the name and drops the link.
    #[serde(default)]
    pub customer_id: Option<i64>,
    #[serde(default)]
    pub rounding_minor: i64,
    #[serde(default)]
    pub tax_minor: i64,
    /// `1` when the goods were taken now and paid for later. A peer that has
    /// never heard of credit sends `0`, which is what every older sale was.
    #[serde(default)]
    pub is_on_credit: i64,
    /// Snapshotted payment term. Empty from a peer too old to send one.
    #[serde(default)]
    pub terms: String,
    #[serde(default)]
    pub due_date: Option<String>,
    /// The number a customer quotes when settling the debt.
    #[serde(default)]
    pub invoice_no: Option<String>,
    /// The number on the paper at the origin. Absent from a peer too old to
    /// send one, and from a sale written before numbers carried a device.
    #[serde(default)]
    pub receipt_no: Option<String>,
    pub lines: Vec<LineDto>,
    pub payments: Vec<PaymentDto>,
    #[serde(default)]
    pub movements: Vec<MovementDto>,
}

/// One line of a sale. The name and unit price are the receipt's, not a
/// catalog lookup: the catalog may have moved on since the sale.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LineDto {
    pub uid: String,
    #[serde(default)]
    pub product_id: Option<i64>,
    pub name: String,
    pub qty: i64,
    pub unit_minor: i64,
    pub total_minor: i64,
    /// How many base units one line unit held: `1` for a loose unit, the pack
    /// size for a sealed pack. Additive: a peer built before packs sold only
    /// base units, which is exactly what the default says.
    #[serde(default = "one")]
    pub unit_factor: i64,
    /// What that unit was called, when it was anything but `unit`.
    #[serde(default)]
    pub unit_label: Option<String>,
}

/// One tender. A sale may be split, so the method is a field rather than three
/// columns on the sale.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PaymentDto {
    pub uid: String,
    pub method: String,
    pub amount_minor: i64,
    pub tendered_minor: i64,
    pub change_minor: i64,
    /// The drawer this tender filled. A later credit payment belongs to the
    /// shift it was taken in, not to the sale it settles.
    #[serde(default)]
    pub shift_uid: Option<String>,
    /// Who took this tender, which can differ from the original cashier.
    #[serde(default)]
    pub user_id: Option<String>,
    /// When the tender was taken at the origin.
    #[serde(default)]
    pub occurred_at: Option<String>,
}

/// One stock movement written by a sale. `delta` is validated against the
/// lines and then recomputed, so the receiver does not have to trust it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MovementDto {
    pub uid: String,
    pub product_id: i64,
    pub delta: i64,
    pub kind: String,
    #[serde(default)]
    pub note: Option<String>,
}

/// A request for a page of the change feed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PullRequest {
    /// `0` is tolerated for clients built before the envelope carried a
    /// version, but new clients always send [`PROTOCOL`].
    #[serde(default)]
    pub protocol: i64,
    pub since_seq: i64,
    pub limit: usize,
    /// The last catalog version the caller applied. A hint only; the response
    /// carries the seller's current version so the caller can decide.
    #[serde(default)]
    pub catalog_version: i64,
}

/// A page of sales plus the seller's identity and catalog version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PullResponse {
    pub protocol: i64,
    pub device_id: String,
    pub device_name: String,
    pub catalog_owner: bool,
    pub catalog_version: i64,
    pub sales: Vec<SaleDto>,
    /// The cursor to send next. Equals `since_seq` when the page is empty.
    pub next_seq: i64,
    /// True when the seller stopped at the page limit and may have more.
    pub has_more: bool,
    pub server_time: String,
}

/// Sales offered to a till. A phone sends its outbox here; a till sends the
/// page it just pulled when relaying to another till.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PushRequest {
    #[serde(default)]
    pub protocol: i64,
    pub sales: Vec<SaleDto>,
}

/// What happened to each offered sale.
///
/// `accepted` includes uids the receiver already knew: that is what lets a
/// phone clear an outbox whose acknowledgement was lost in transit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PushResponse {
    pub protocol: i64,
    pub accepted: Vec<String>,
    pub rejected: Vec<Reject>,
    pub server_time: String,
}

/// A sale the receiver refused, with the reason shown in a log or admin view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Reject {
    pub uid: String,
    pub reason: String,
}

/// The accent family for a shop, as hex strings. Derived on the till so a phone
/// never has to do colour maths in a WebView. `accent` is the fill, `accent_text`
/// the ink on it, and `accent_soft` the pale wash behind selected rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct BrandColors {
    pub accent: String,
    pub accent_text: String,
    pub accent_soft: String,
}

/// The catalog, as the authoring till publishes it.
///
/// A replica applies products and categories by id and archives what the owner
/// no longer lists. `staff` is a read-only directory for pairing and the phone:
/// it carries no credential or PIN, and a desktop replica does not write it
/// into `users` because a login is local policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CatalogSnapshot {
    #[serde(default)]
    pub protocol: i64,
    pub version: i64,
    /// The shop's accent, derived for a light surface by the authoring till.
    /// Absent from older snapshots and from tills using the default accent;
    /// either way the companion keeps its neutral default. Branding only: a
    /// replica must not write it back into its own catalog.
    #[serde(default)]
    pub brand: Option<BrandColors>,

    pub currency: String,
    /// Decimal places the currency is written with: `0` for UGX, `2` for KES.
    /// The phone needs it to show a cached price and to read a manual one.
    #[serde(default)]
    pub currency_exponent: i64,
    pub cash_step_minor: i64,
    pub tax_rate_percent: i64,
    pub products: Vec<ProductDto>,
    pub categories: Vec<CategoryDto>,
    pub staff: Vec<StaffDto>,
    /// The shop's regular customers and their rates. Absent from an older
    /// owner's snapshot, which is the same as a shop that has none.
    #[serde(default)]
    pub customers: Vec<CustomerDto>,
}

/// One regular customer. Like a product, `id` is the authoring till's rowid and
/// a replica adopts it, so the same customer is the same customer everywhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CustomerDto {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub phone: Option<String>,
    /// The rate taken off the basket, in basis points.
    #[serde(default)]
    pub discount_bp: i64,
    /// The most this customer may owe; zero from an older peer.
    #[serde(default)]
    pub credit_limit_minor: i64,
    #[serde(default)]
    pub archived: i64,
}

/// One catalog product. `id` is the authoring till's rowid and is stable for
/// the life of that catalog; a replica uses it as its own id so the same
/// product is the same product on every till.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ProductDto {
    pub id: i64,
    pub name: String,
    pub price_minor: i64,
    #[serde(default)]
    pub barcode: Option<String>,
    /// The shop's own reorder key. Absent from a snapshot written by an older
    /// till, which is why it defaults to `None` rather than failing the pull.
    #[serde(default)]
    pub sku: Option<String>,
    pub category: String,
    #[serde(default)]
    pub category_id: Option<i64>,
    #[serde(default)]
    pub tracked: i64,
    #[serde(default)]
    pub archived: i64,
    /// What one base unit is called: `tablet`, `sachet`, `unit`.
    #[serde(default = "unit_label")]
    pub unit_label: String,
    /// How many base units one sealed pack holds. `1` means the product has no
    /// pack.
    #[serde(default = "one")]
    pub pack_size: i64,
    /// The sealed pack's price, when it is sold as a pack.
    #[serde(default)]
    pub pack_price_minor: Option<i64>,
    /// The barcode printed on the box. The loose barcode stays in `barcode`.
    #[serde(default)]
    pub pack_barcode: Option<String>,
    /// Loose-unit price breaks, ascending by quantity. Empty on a peer older
    /// than this field, and always empty for a pack: the box price is already
    /// the bulk deal.
    #[serde(default)]
    pub price_breaks: Vec<PriceBreakDto>,
}

/// One rung of a product's loose-unit price ladder: from `min_qty` units upward,
/// one costs `price_minor`. The shelf price is the rung below the first break,
/// so `min_qty` is two or more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PriceBreakDto {
    pub min_qty: i64,
    pub price_minor: i64,
}

/// One category row. Categories are upserted by id and never deleted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CategoryDto {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub color: Option<String>,
}

/// A person the phone may attribute a sale to. No credential, no PIN.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct StaffDto {
    pub id: String,
    pub name: String,
    /// The stable stored spelling: `cashier`, `manager`, `owner`.
    pub role: String,
}

/// The generic frame the worker will carry when the replication engine is
/// extracted for a second product.
///
/// It exists now so the boundary is written down rather than discovered later:
/// a change is an opaque payload with a portable id, an origin and a sequence,
/// not a `SaleDto`. POS's worker still deals in sales in Phase 2; the frame is
/// the seam, not a second code path.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ChangeRecord {
    pub uid: String,
    pub origin_device: String,
    pub seq: i64,
    pub occurred_at: String,
    pub payload: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An older till has no `brand` key. That must still parse, and must not
    /// paint a paired companion with a stale colour from a previous snapshot.
    #[test]
    fn a_catalog_snapshot_without_brand_is_valid() {
        let json = r#"{"version":1,"currency":"UGX","cash_step_minor":1,
                       "tax_rate_percent":0,"products":[],"categories":[],"staff":[]}"#;
        let snapshot: CatalogSnapshot = serde_json::from_str(json).expect("old snapshot");
        assert_eq!(snapshot.brand, None);
    }

    #[test]
    fn brand_colours_use_snake_case_keys() {
        let json = r##"{"accent":"#2563eb","accent_text":"#ffffff","accent_soft":"#e8eefe"}"##;
        let brand: BrandColors = serde_json::from_str(json).expect("brand");
        assert_eq!(brand.accent, "#2563eb");
        assert_eq!(
            serde_json::to_value(brand).unwrap()["accent_text"],
            "#ffffff"
        );
    }
}
