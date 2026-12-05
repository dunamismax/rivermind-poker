// The words of friends, profiles and invites to tables (P11.4), kept apart from the pages
// so the iPhone app can show the same ones (`FriendWords.swift`, held by the display fixture).
import type { Friend, FriendInvite, Presence, PublicProfile } from '../protocol-v2.ts';

export const FRIENDS_TITLE = 'Friends';
export const FRIENDS_NOTE =
	'Add friends by their username. Friends see whether you are on the site or at a table, and can invite you to theirs. Blocking someone ends a friendship.';
export const NO_FRIENDS = 'No friends yet. Add one by their username.';
export const INVITES_TITLE = 'Invites to tables';
export const ADD_LABEL = 'Username';
export const HIDDEN_PROFILE = 'This player keeps their profile to their friends.';

export const PRESENCE_LABELS: Record<Presence, string> = {
	offline: 'Away',
	online: 'On the site',
	playing: 'At a table'
};

const count = (n: number) => n.toLocaleString('en-US');

/** What a row of the friend list says under the name. */
export function friendLine(friend: Friend): string {
	if (friend.status === 'incoming') return 'Asks to be your friend';
	if (friend.status === 'outgoing') return 'Waiting for them to accept';
	const where = PRESENCE_LABELS[friend.presence ?? 'offline'];
	return friend.presence === 'playing'
		? friend.table_name
			? `${where}: ${friend.table_name}`
			: `${where} (private)`
		: where;
}

/** An invite to a friend's table, in words. */
export function inviteText(invite: FriendInvite): string {
	const t = invite.table;
	return `${invite.from} invites you to ${t.name}: ${t.seat_count} seats, blinds ${count(t.small_blind)}/${count(t.big_blind)}.`;
}

/** What two players have played together. */
export function mutualLine(profile: PublicProfile): string | null {
	if (profile.you) return null;
	if (profile.mutual_hands === 0) return 'You have not played a hand together yet.';
	const hands = `${count(profile.mutual_hands)} hand${profile.mutual_hands === 1 ? '' : 's'}`;
	const tables = `${count(profile.mutual_tables)} table${profile.mutual_tables === 1 ? '' : 's'}`;
	return `You have played ${hands} together, at ${tables}.`;
}

/** The button a profile offers, by how the two stand, or null for none. */
export function relationAction(
	profile: PublicProfile
): { label: string; kind: 'add' | 'accept' | 'remove' } | null {
	if (profile.you) return null;
	switch (profile.relation) {
		case 'friends':
			return { label: 'Remove friend', kind: 'remove' };
		case 'incoming':
			return { label: 'Accept friend request', kind: 'accept' };
		case 'outgoing':
			return { label: 'Cancel friend request', kind: 'remove' };
		default:
			return { label: 'Add friend', kind: 'add' };
	}
}
