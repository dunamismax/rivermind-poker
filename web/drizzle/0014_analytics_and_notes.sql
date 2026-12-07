CREATE TABLE "player_notes" (
	"author_id" varchar(64) NOT NULL,
	"target_ref" varchar(32) NOT NULL,
	"tag" varchar(16),
	"note" text DEFAULT '' NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pk_player_notes" PRIMARY KEY("author_id","target_ref"),
	CONSTRAINT "ck_player_notes_tag" CHECK (tag IS NULL OR tag IN ('tag', 'lag', 'nit', 'station', 'maniac', 'friend')),
	CONSTRAINT "ck_player_notes_note" CHECK (char_length(note) <= 500)
);
--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "all_in_ev_net" double precision;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "showdown_net" bigint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "non_showdown_net" bigint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "dealt_count" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "cbet_chance" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "cbet" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "fold_to_cbet_chance" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "fold_to_cbet" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "fold_to_3bet_chance" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "fold_to_3bet" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "four_bet_chance" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "four_bet" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "steal_chance" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "steal" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "fold_to_steal_chance" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "fold_to_steal" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "wwsf_won" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "limp_chance" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "limp" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "check_raise_chances" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "check_raises" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "folded_street" smallint;--> statement-breakpoint
ALTER TABLE "player_notes" ADD CONSTRAINT "fk_player_notes_author_id_players" FOREIGN KEY ("author_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ix_player_notes_author_id" ON "player_notes" USING btree ("author_id");--> statement-breakpoint
CREATE INDEX "ix_player_notes_target_ref" ON "player_notes" USING btree ("target_ref");--> statement-breakpoint
CREATE INDEX "ix_hand_players_leak_unfilled" ON "hand_players" USING btree ("hand_id") WHERE all_in_ev_net IS NULL AND player_id IS NOT NULL;--> statement-breakpoint
ALTER TABLE "hand_players" ADD CONSTRAINT "ck_hand_players_dealt_count" CHECK (dealt_count IS NULL OR dealt_count BETWEEN 2 AND 9);--> statement-breakpoint
ALTER TABLE "hand_players" ADD CONSTRAINT "ck_hand_players_folded_street" CHECK (folded_street IS NULL OR folded_street BETWEEN 0 AND 3);