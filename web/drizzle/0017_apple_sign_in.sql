ALTER TABLE "player_accounts" DROP CONSTRAINT "ck_player_accounts_provider";--> statement-breakpoint
ALTER TABLE "player_accounts" ADD COLUMN "token" text;--> statement-breakpoint
ALTER TABLE "player_accounts" ADD CONSTRAINT "ck_player_accounts_provider" CHECK (provider IN ('google', 'apple'));