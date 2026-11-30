ALTER TABLE "hand_players" ADD COLUMN "big_blind" bigint;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "vpip" boolean;--> statement-breakpoint
ALTER TABLE "hand_players" ADD COLUMN "pfr" boolean;--> statement-breakpoint
CREATE INDEX "ix_hand_players_player_id_hand_id" ON "hand_players" USING btree ("player_id","hand_id");--> statement-breakpoint
CREATE INDEX "ix_hand_players_unfilled" ON "hand_players" USING btree ("hand_id") WHERE big_blind IS NULL;