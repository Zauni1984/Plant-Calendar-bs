-- Subscriptions bought through Google Play in the Android app (TWA).
-- One row per purchase token. The token is bound to the first account that
-- presents it; users.plan is the best of Stripe, voucher and an entitled row
-- here (repos::apply_effective_plan). Google handles payment and receipts,
-- so no invoice is created for these. Deleted with the account: a still
-- running Play subscription can then be restored into a new account from the
-- same Google account (the app re-verifies Play's purchase list).

CREATE TABLE IF NOT EXISTS google_play_purchases (
    purchase_token TEXT PRIMARY KEY,
    user_id UUID NULL REFERENCES users(user_id) ON DELETE CASCADE,
    product_id TEXT NOT NULL,
    plan TEXT NOT NULL,
    subscription_state TEXT NOT NULL,      -- SUBSCRIPTION_STATE_* from the Play API
    entitled BOOLEAN NOT NULL DEFAULT FALSE,
    expiry_time TIMESTAMPTZ NULL,
    auto_renewing BOOLEAN NOT NULL DEFAULT FALSE,
    acknowledged BOOLEAN NOT NULL DEFAULT FALSE,
    linked_purchase_token TEXT NULL,       -- the subscription this one replaced
    replaced BOOLEAN NOT NULL DEFAULT FALSE,
    latest_order_id TEXT NULL,
    test_purchase BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_google_play_user ON google_play_purchases(user_id);
CREATE INDEX IF NOT EXISTS idx_google_play_expiry ON google_play_purchases(expiry_time) WHERE entitled;
