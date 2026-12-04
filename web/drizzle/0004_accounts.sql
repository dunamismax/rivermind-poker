CREATE TABLE "player_accounts" (
	"provider" varchar(16) NOT NULL,
	"subject" varchar(255) NOT NULL,
	"player_id" varchar(64) NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pk_player_accounts" PRIMARY KEY("provider","subject"),
	CONSTRAINT "uq_player_accounts_player_id" UNIQUE("player_id"),
	CONSTRAINT "ck_player_accounts_provider" CHECK (provider IN ('google'))
);
--> statement-breakpoint
ALTER TABLE "players" ADD COLUMN "username" text;--> statement-breakpoint
ALTER TABLE "players" ADD COLUMN "username_changed_at" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "players" ADD COLUMN "sessions_after" timestamp with time zone;--> statement-breakpoint
ALTER TABLE "player_accounts" ADD CONSTRAINT "fk_player_accounts_player_id_players" FOREIGN KEY ("player_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "uq_players_username_lower" ON "players" USING btree (lower("username"));--> statement-breakpoint
ALTER TABLE "players" ADD CONSTRAINT "ck_players_username" CHECK (username IS NULL OR (char_length(username) BETWEEN 3 AND 20 AND username = handle));