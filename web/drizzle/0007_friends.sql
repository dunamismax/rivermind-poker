CREATE TABLE "friendships" (
	"requester_id" varchar(64) NOT NULL,
	"addressee_id" varchar(64) NOT NULL,
	"status" varchar(16) NOT NULL,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"accepted_at" timestamp with time zone,
	CONSTRAINT "pk_friendships" PRIMARY KEY("requester_id","addressee_id"),
	CONSTRAINT "ck_friendships_status" CHECK (status IN ('pending', 'accepted')),
	CONSTRAINT "ck_friendships_not_self" CHECK (requester_id <> addressee_id),
	CONSTRAINT "ck_friendships_accepted_at" CHECK ((status = 'accepted') = (accepted_at IS NOT NULL))
);
--> statement-breakpoint
ALTER TABLE "friendships" ADD CONSTRAINT "fk_friendships_requester_id_players" FOREIGN KEY ("requester_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
ALTER TABLE "friendships" ADD CONSTRAINT "fk_friendships_addressee_id_players" FOREIGN KEY ("addressee_id") REFERENCES "players"("id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "ix_friendships_addressee_id" ON "friendships" USING btree ("addressee_id");--> statement-breakpoint
CREATE UNIQUE INDEX "uq_friendships_pair" ON "friendships" USING btree (least("requester_id", "addressee_id"),greatest("requester_id", "addressee_id"));