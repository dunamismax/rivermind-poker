CREATE TABLE "tournament_results" (
	"table_id" varchar(64) NOT NULL,
	"player_id" varchar(64) NOT NULL,
	"place" smallint NOT NULL,
	"prize" bigint NOT NULL,
	"entrants" smallint NOT NULL,
	"buy_in" bigint NOT NULL,
	"finished_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pk_tournament_results" PRIMARY KEY("table_id","player_id"),
	CONSTRAINT "ck_tournament_results_place" CHECK (place BETWEEN 1 AND entrants),
	CONSTRAINT "ck_tournament_results_prize" CHECK (prize >= 0),
	CONSTRAINT "ck_tournament_results_buy_in" CHECK (buy_in >= 0)
);
--> statement-breakpoint
ALTER TABLE "ledger_entries" DROP CONSTRAINT "ck_ledger_entries_kind";--> statement-breakpoint
ALTER TABLE "ledger_entries" DROP CONSTRAINT "ck_ledger_entries_direction";--> statement-breakpoint
ALTER TABLE "tournament_results" ADD CONSTRAINT "fk_tournament_results_player_id_players" FOREIGN KEY ("player_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ix_tournament_results_player_id" ON "tournament_results" USING btree ("player_id");--> statement-breakpoint
CREATE INDEX "ix_tournament_results_finished_at" ON "tournament_results" USING btree ("finished_at");--> statement-breakpoint
ALTER TABLE "ledger_entries" ADD CONSTRAINT "ck_ledger_entries_kind" CHECK (kind IN ('grant', 'top_up', 'buy_in', 'rebuy', 'cash_out', 'refund', 'reload_daily', 'reload_bust', 'tourney_entry', 'tourney_prize', 'tourney_refund'));--> statement-breakpoint
ALTER TABLE "ledger_entries" ADD CONSTRAINT "ck_ledger_entries_direction" CHECK ((kind IN ('grant', 'top_up', 'cash_out', 'refund', 'reload_daily', 'reload_bust', 'tourney_prize', 'tourney_refund')) = (amount > 0));