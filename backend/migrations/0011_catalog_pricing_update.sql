-- Pedro approved the new Tenorio Fotografias table on 2026-12-23:
-- Essencial 29990/32990, Completo 44990/49990, Premium 59990/65990 cents.
-- Forward-only update of already seeded catalog rows; 0008 stays untouched.
UPDATE catalog_items
SET pix_price_cents = 29990, card_price_cents = 32990, updated_at = NOW()
WHERE item_id = 'pacote-essencial';

UPDATE catalog_items
SET pix_price_cents = 44990, card_price_cents = 49990, updated_at = NOW()
WHERE item_id = 'pacote-completo';

UPDATE catalog_items
SET pix_price_cents = 59990, card_price_cents = 65990, updated_at = NOW()
WHERE item_id = 'pacote-premium';
