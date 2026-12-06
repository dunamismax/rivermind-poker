CREATE TABLE "hand_bookmarks" (
	"player_id" varchar(64) NOT NULL,
	"hand_id" bigint NOT NULL,
	"tags" jsonb DEFAULT '[]'::jsonb NOT NULL,
	"note" text DEFAULT '' NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "pk_hand_bookmarks" PRIMARY KEY("player_id","hand_id"),
	CONSTRAINT "ck_hand_bookmarks_note" CHECK (char_length(note) <= 500)
);
--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "hole_cards" text;--> statement-breakpoint
ALTER TABLE "hands" ADD COLUMN "seat_count" smallint;--> statement-breakpoint
ALTER TABLE "hands" ADD COLUMN "small_blind" bigint;--> statement-breakpoint
ALTER TABLE "hands" ADD COLUMN "board_cards" text;--> statement-breakpoint
ALTER TABLE "hands" ADD COLUMN "showdown" boolean;--> statement-breakpoint
ALTER TABLE "hands" ADD COLUMN "format_kind" varchar(16);--> statement-breakpoint
ALTER TABLE "hands" ADD COLUMN "pot" bigint;--> statement-breakpoint
ALTER TABLE "hand_bookmarks" ADD CONSTRAINT "fk_hand_bookmarks_player_id_players" FOREIGN KEY ("player_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "hand_bookmarks" ADD CONSTRAINT "fk_hand_bookmarks_hand_id_hands" FOREIGN KEY ("hand_id") REFERENCES "hands"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ix_hand_bookmarks_player_id" ON "hand_bookmarks" USING btree ("player_id");--> statement-breakpoint
CREATE INDEX "ix_hand_players_hole_unfilled" ON "hand_players" USING btree ("hand_id") WHERE hole_cards IS NULL AND player_id IS NOT NULL;--> statement-breakpoint
CREATE INDEX "ix_hands_format_kind_id" ON "hands" USING btree ("format_kind","id");--> statement-breakpoint
CREATE INDEX "ix_hands_summary_unfilled" ON "hands" USING btree ("id") WHERE format_kind IS NULL AND ended_at IS NOT NULL;--> statement-breakpoint
ALTER TABLE "hands" ADD CONSTRAINT "ck_hands_format_kind" CHECK (format_kind IS NULL OR format_kind IN ('cash', 'tournament', 'practice'));