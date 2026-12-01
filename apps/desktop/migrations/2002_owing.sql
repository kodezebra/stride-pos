-- Who owes whom, in one additive migration. Every column is optional or has a
-- constant default, so an existing shop database upgrades in place.
--
-- Customer side: a limit is the most a regular may owe. Zero means no credit
-- may be extended. Terms are snapshotted on the sale, like the receipt number,
-- because a later change to a customer must not rewrite an old debt.
ALTER TABLE customers ADD COLUMN credit_limit_minor INTEGER NOT NULL DEFAULT 0
    CHECK (credit_limit_minor >= 0);

ALTER TABLE sales ADD COLUMN terms TEXT NOT NULL DEFAULT 'cash';
ALTER TABLE sales ADD COLUMN due_date TEXT;
ALTER TABLE sales ADD COLUMN invoice_no TEXT;
CREATE INDEX IF NOT EXISTS sales_due_date ON sales (due_date)
    WHERE due_date IS NOT NULL;

-- Supplier side: terms are days from receiving a trip to its due date. Zero
-- means the trip is due when it arrives, which is the normal market purchase.
ALTER TABLE suppliers ADD COLUMN payment_terms_days INTEGER NOT NULL DEFAULT 0
    CHECK (payment_terms_days >= 0);
ALTER TABLE purchases ADD COLUMN due_date TEXT;

-- A payment against a received trip. Append-only: a wrong payment is corrected
-- by a manager with a reversal note, never by editing the row. The balance is
-- derived from these rows, so it cannot drift from the money paid.
CREATE TABLE IF NOT EXISTS supplier_payments (
    id           INTEGER PRIMARY KEY,
    purchase_id  INTEGER NOT NULL REFERENCES purchases(id),
    supplier_id  TEXT REFERENCES suppliers(id),
    amount_minor INTEGER NOT NULL CHECK (amount_minor > 0),
    method       TEXT NOT NULL DEFAULT 'cash',
    reference    TEXT,
    note         TEXT,
    created_at   TEXT NOT NULL DEFAULT (datetime('now')),
    user_id      TEXT REFERENCES users(id)
);
CREATE INDEX IF NOT EXISTS supplier_payments_purchase
    ON supplier_payments (purchase_id);
CREATE INDEX IF NOT EXISTS supplier_payments_supplier
    ON supplier_payments (supplier_id);
