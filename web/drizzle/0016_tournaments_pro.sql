CREATE TABLE "scheduled_tournaments" (
	"id" varchar(64) NOT NULL,
	"name" text NOT NULL,
	"recurrence" varchar(16) NOT NULL,
	"next_start_at" timestamp with time zone NOT NULL,
	"day_of_week" smallint,
	"minute_of_day" smallint,
	"seats" smallint NOT NULL,
	"field" smallint NOT NULL,
	"buy_in" bigint NOT NULL,
	"level_seconds" integer NOT NULL,
	"structure" varchar(16) DEFAULT 'standard' NOT NULL,
	"ante_mode" varchar(16) DEFAULT 'classic' NOT NULL,
	"bots" varchar(40),
	"late_reg_levels" smallint DEFAULT 0 NOT NULL,
	"reentry_allowed" boolean DEFAULT false NOT NULL,
	"addon_allowed" boolean DEFAULT false NOT NULL,
	"pko" boolean DEFAULT false NOT NULL,
	"break_every_levels" smallint DEFAULT 0 NOT NULL,
	"club_id" varchar(64),
	"created_by" varchar(64),
	"active_tournament_id" varchar(64),
	"notified_start_at" timestamp with time zone,
	"enabled" boolean DEFAULT true NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pk_scheduled_tournaments" PRIMARY KEY("id"),
	CONSTRAINT "ck_scheduled_tournaments_recurrence" CHECK (recurrence IN ('once', 'daily', 'weekly')),
	CONSTRAINT "ck_scheduled_tournaments_seats" CHECK (seats IN (2, 6, 9)),
	CONSTRAINT "ck_scheduled_tournaments_field" CHECK (field BETWEEN 2 AND 100),
	CONSTRAINT "ck_scheduled_tournaments_buy_in" CHECK (buy_in >= 0),
	CONSTRAINT "ck_scheduled_tournaments_level_seconds" CHECK (level_seconds >= 30),
	CONSTRAINT "ck_scheduled_tournaments_structure" CHECK (structure IN ('standard', 'turbo', 'hyper', 'shootout')),
	CONSTRAINT "ck_scheduled_tournaments_ante_mode" CHECK (ante_mode IN ('classic', 'bba')),
	CONSTRAINT "ck_scheduled_tournaments_late_reg" CHECK (late_reg_levels >= 0),
	CONSTRAINT "ck_scheduled_tournaments_break" CHECK (break_every_levels >= 0)
);
--> statement-breakpoint
ALTER TABLE "ledger_entries" DROP CONSTRAINT "ck_ledger_entries_kind";--> statement-breakpoint
ALTER TABLE "ledger_entries" DROP CONSTRAINT "ck_ledger_entries_direction";--> statement-breakpoint
ALTER TABLE "push_settings" ADD COLUMN "tournament" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "push_settings" ADD COLUMN "waitlist" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "scheduled_tournaments" ADD CONSTRAINT "fk_scheduled_tournaments_club_id_clubs" FOREIGN KEY ("club_id") REFERENCES "clubs"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "scheduled_tournaments" ADD CONSTRAINT "fk_scheduled_tournaments_created_by_players" FOREIGN KEY ("created_by") REFERENCES "players"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ix_scheduled_tournaments_next_start" ON "scheduled_tournaments" USING btree ("next_start_at");--> statement-breakpoint
CREATE INDEX "ix_scheduled_tournaments_club_id" ON "scheduled_tournaments" USING btree ("club_id");--> statement-breakpoint
ALTER TABLE "ledger_entries" ADD CONSTRAINT "ck_ledger_entries_kind" CHECK (kind IN ('grant', 'top_up', 'buy_in', 'rebuy', 'cash_out', 'refund', 'reload_daily', 'reload_bust', 'tourney_entry', 'tourney_prize', 'tourney_refund', 'tourney_reentry', 'tourney_addon', 'tourney_bounty'));--> statement-breakpoint
ALTER TABLE "ledger_entries" ADD CONSTRAINT "ck_ledger_entries_direction" CHECK ((kind IN ('grant', 'top_up', 'cash_out', 'refund', 'reload_daily', 'reload_bust', 'tourney_prize', 'tourney_refund', 'tourney_bounty')) = (amount > 0));