ALTER TABLE "hand_players" ADD COLUMN "position" varchar(3);--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "three_bet_chance" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "three_bet" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "street_seen" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "showdown" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "showdown_won" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "pot" bigint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "flop_bets" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "flop_calls" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "turn_bets" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "turn_calls" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "river_bets" smallint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "river_calls" smallint;--> statement-breakpoint
ALTER TABLE "players" ADD COLUMN "listed" boolean DEFAULT true NOT NULL;--> statement-breakpoint
CREATE INDEX "ix_hand_players_detail_unfilled" ON "hand_players" USING btree ("hand_id") WHERE street_seen IS NULL AND player_id IS NOT NULL;--> statement-breakpoint
CREATE INDEX "ix_hands_ended_at" ON "hands" USING btree ("ended_at");--> statement-breakpoint
ALTER TABLE "hand_players" ADD CONSTRAINT "ck_hand_players_position" CHECK (position IS NULL OR position IN ('EP', 'MP', 'CO', 'BTN', 'SB', 'BB'));