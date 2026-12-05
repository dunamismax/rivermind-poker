ALTER TABLE "ledger_entries" DROP CONSTRAINT "ck_ledger_entries_kind";--> statement-breakpoint
ALTER TABLE "ledger_entries" DROP CONSTRAINT "ck_ledger_entries_direction";--> statement-breakpoint
ALTER TABLE "players" ADD COLUMN "reload_count" integer DEFAULT 0 NOT NULL;--> statement-breakpoint
ALTER TABLE "players" ADD COLUMN "reloaded" bigint DEFAULT '0' NOT NULL;--> statement-breakpoint
ALTER TABLE "ledger_entries" ADD CONSTRAINT "ck_ledger_entries_kind" CHECK (kind IN ('grant', 'top_up', 'buy_in', 'rebuy', 'cash_out', 'refund', 'reload_daily', 'reload_bust'));--> statement-breakpoint
ALTER TABLE "ledger_entries" ADD CONSTRAINT "ck_ledger_entries_direction" CHECK ((kind IN ('grant', 'top_up', 'cash_out', 'refund', 'reload_daily', 'reload_bust')) = (amount > 0));--> statement-breakpoint
ALTER TABLE "players" ADD CONSTRAINT "ck_players_reloads" CHECK (reload_count >= 0 AND reloaded >= 0);--> statement-breakpoint
UPDATE "players" SET "reload_count" = r."count", "reloaded" = r."total" FROM (SELECT "player_id", count(*)::integer AS "count", sum("amount")::bigint AS "total" FROM "ledger_entries" WHERE "kind" = 'top_up' GROUP BY "player_id") AS r WHERE "players"."id" = r."player_id";
