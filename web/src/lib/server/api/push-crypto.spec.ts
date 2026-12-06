// Web Push encryption and VAPID (P11.5), held to RFC 8291's worked example (section 5 and
// appendix A) byte for byte, and VAPID tokens to their verification.
import { createPublicKey, verify } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import { encryptPush, newVapidKeys, vapidAuthorization, vapidKeysValid } from './push-crypto.ts';

const unb64 = (text: string) => Buffer.from(text.replace(/\s+/g, ''), 'base64url');

describe('Web Push encryption (RFC 8291)', () => {
	it('seals the RFC’s example to the octet', () => {
		const body = encryptPush(
			Buffer.from('When I grow up, I want to be a watermelon'),
			{
				p256dh:
					'BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4',
				auth: 'BTBZMqHH6r4Tts7J_aSIgg'
			},
			{
				salt: unb64('DGv6ra1nlYgDCS1FRnbzlw'),
				senderPrivate: unb64('yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw')
			}
		);
		expect(body.toString('base64url')).toBe(
			(
				'DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml' +
				'mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT' +
				'pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN'
			).replace(/=+$/, '')
		);
	});

	it('refuses keys that are not a subscription’s', () => {
		const keys = { p256dh: 'AAAA', auth: 'BTBZMqHH6r4Tts7J_aSIgg' };
		expect(() => encryptPush(Buffer.from('x'), keys)).toThrow(RangeError);
	});
});

describe('VAPID (RFC 8292)', () => {
	it('signs a token for the push service’s origin that its public key verifies', () => {
		const keys = newVapidKeys();
		expect(vapidKeysValid(keys)).toBe(true);
		expect(vapidKeysValid({ ...keys, privateKey: newVapidKeys().privateKey })).toBe(false);
		const header = vapidAuthorization(
			'https://fcm.googleapis.com/fcm/send/abc',
			keys,
			'https://rivermindpoker.com',
			1000
		);
		const [, token, k] = /^vapid t=([^,]+), k=(.+)$/.exec(header)!;
		expect(k).toBe(keys.publicKey);
		const [h, c, s] = token.split('.');
		expect(JSON.parse(Buffer.from(c, 'base64url').toString())).toEqual({
			aud: 'https://fcm.googleapis.com',
			exp: 1000 + 12 * 3600,
			sub: 'https://rivermindpoker.com'
		});
		const point = unb64(keys.publicKey);
		const key = createPublicKey({
			format: 'jwk',
			key: {
				kty: 'EC',
				crv: 'P-256',
				x: point.subarray(1, 33).toString('base64url'),
				y: point.subarray(33).toString('base64url')
			}
		});
		expect(
			verify('sha256', Buffer.from(`${h}.${c}`), { key, dsaEncoding: 'ieee-p1363' }, unb64(s))
		).toBe(true);
	});
});
