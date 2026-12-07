CREATE TABLE "club_members" (
	"club_id" varchar(64) NOT NULL,
	"player_id" varchar(64) NOT NULL,
	"role" varchar(16) NOT NULL,
	"joined_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pk_club_members" PRIMARY KEY("club_id","player_id"),
	CONSTRAINT "ck_club_members_role" CHECK (role IN ('owner', 'admin', 'member'))
);
--> statement-breakpoint
CREATE TABLE "clubs" (
	"id" varchar(64) NOT NULL,
	"name" text NOT NULL,
	"tag" varchar(5) NOT NULL,
	"invite_code" varchar(32) NOT NULL,
	"owner_id" varchar(64) NOT NULL,
	"season_started_at" timestamp with time zone DEFAULT now() NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pk_clubs" PRIMARY KEY("id"),
	CONSTRAINT "uq_clubs_invite_code" UNIQUE("invite_code"),
	CONSTRAINT "ck_clubs_name" CHECK (char_length(name) BETWEEN 3 AND 32),
	CONSTRAINT "ck_clubs_tag" CHECK (char_length(tag) BETWEEN 2 AND 5)
);
--> statement-breakpoint
CREATE TABLE "drill_progress" (
	"player_id" varchar(64) NOT NULL,
	"drill_id" varchar(40) NOT NULL,
	"attempts" integer DEFAULT 0 NOT NULL,
	"solid_count" integer DEFAULT 0 NOT NULL,
	"mixed_count" integer DEFAULT 0 NOT NULL,
	"unusual_count" integer DEFAULT 0 NOT NULL,
	"streak" integer DEFAULT 0 NOT NULL,
	"best_streak" integer DEFAULT 0 NOT NULL,
	"mastery_score" double precision DEFAULT 0 NOT NULL,
	"ease_factor" double precision DEFAULT 2.5 NOT NULL,
	"interval_days" double precision DEFAULT 0 NOT NULL,
	"next_review_at" timestamp with time zone,
	"last_practiced_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pk_drill_progress" PRIMARY KEY("player_id","drill_id"),
	CONSTRAINT "ck_drill_progress_counts" CHECK (attempts >= 0 AND solid_count >= 0 AND mixed_count >= 0 AND unusual_count >= 0 AND streak >= 0 AND best_streak >= 0),
	CONSTRAINT "ck_drill_progress_mastery" CHECK (mastery_score >= 0 AND mastery_score <= 100),
	CONSTRAINT "ck_drill_progress_ease" CHECK (ease_factor >= 1.3 AND interval_days >= 0)
);
--> statement-breakpoint
ALTER TABLE "poker_tables" ADD COLUMN "club_id" varchar(64);--> statement-breakpoint
ALTER TABLE "push_settings" ADD COLUMN "club" boolean DEFAULT false NOT NULL;--> statement-breakpoint
ALTER TABLE "tournament_results" ADD COLUMN "club_id" varchar(64);--> statement-breakpoint
ALTER TABLE "tournaments" ADD COLUMN "club_id" varchar(64);--> statement-breakpoint
ALTER TABLE "club_members" ADD CONSTRAINT "fk_club_members_club_id_clubs" FOREIGN KEY ("club_id") REFERENCES "clubs"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "club_members" ADD CONSTRAINT "fk_club_members_player_id_players" FOREIGN KEY ("player_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "clubs" ADD CONSTRAINT "fk_clubs_owner_id_players" FOREIGN KEY ("owner_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "drill_progress" ADD CONSTRAINT "fk_drill_progress_player_id_players" FOREIGN KEY ("player_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ix_club_members_player_id" ON "club_members" USING btree ("player_id");--> statement-breakpoint
CREATE INDEX "ix_clubs_owner_id" ON "clubs" USING btree ("owner_id");--> statement-breakpoint
CREATE INDEX "ix_drill_progress_player_id" ON "drill_progress" USING btree ("player_id");--> statement-breakpoint
ALTER TABLE "poker_tables" ADD CONSTRAINT "fk_poker_tables_club_id_clubs" FOREIGN KEY ("club_id") REFERENCES "clubs"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "tournament_results" ADD CONSTRAINT "fk_tournament_results_club_id_clubs" FOREIGN KEY ("club_id") REFERENCES "clubs"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "tournaments" ADD CONSTRAINT "fk_tournaments_club_id_clubs" FOREIGN KEY ("club_id") REFERENCES "clubs"("id") ON DELETE set null ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ix_poker_tables_club_id" ON "poker_tables" USING btree ("club_id");--> statement-breakpoint
CREATE INDEX "ix_tournament_results_club_id" ON "tournament_results" USING btree ("club_id");--> statement-breakpoint
CREATE INDEX "ix_tournaments_club_id" ON "tournaments" USING btree ("club_id");