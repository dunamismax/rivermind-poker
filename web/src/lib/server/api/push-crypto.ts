/**
 * Web Push's message encryption (RFC 8291, with RFC 8188's aes128gcm) and its VAPID
 * authorization (RFC 8292), on node:crypto alone (P11.5). Held to RFC 8291's worked
 * example byte for byte by push.spec.ts. No third party learns anything from a push but
 * that one was sent: its body is sealed to the subscribing browser's key.
 */
import {
	createCipheriv,
	createECDH,
	createHmac,
	createPrivateKey,
	createPublicKey,
	generateKeyPairSync,
	randomBytes,
	sign
} from 'node:crypto';

const b64 = (data: Buffer | Uint8Array): string => Buffer.from(data).toString('base64url');
const unb64 = (text: string): Buffer => Buffer.from(text, 'base64url');

function hmac(key: Buffer, data: Buffer): Buffer {
	return createHmac('sha256', key).update(data).digest();
}

/** HKDF (RFC 5869) with SHA-256, for at most 32 octets. */
function hkdf(salt: Buffer, ikm: Buffer, info: Buffer, length: number): Buffer {
	const prk = hmac(salt, ikm);
	return hmac(prk, Buffer.concat([info, Buffer.from([1])])).subarray(0, length);
}

/** A browser's push subscription keys, as `PushSubscription.toJSON()` gives them. */
export interface SubscriptionKeys {
	/** The user agent's P-256 public key, uncompressed, base64url. */
	p256dh: string;
	/** Its authentication secret, base64url. */
	auth: string;
}

/** Fixed inputs a test passes to reproduce RFC 8291's example; random otherwise. */
export interface EncryptInputs {
	salt?: Buffer;
	/** The application server's ephemeral private key, raw 32 octets. */
	senderPrivate?: Buffer;
}

/**
 * Encrypt `plaintext` for a subscription: one aes128gcm record (RFC 8188) of record
 * size 4096, its header carrying the salt and the sender's ephemeral public key.
 */
export function encryptPush(
	plaintext: Buffer,
	keys: SubscriptionKeys,
	inputs: EncryptInputs = {}
): Buffer {
	const uaPublic = unb64(keys.p256dh);
	const authSecret = unb64(keys.auth);
	if (uaPublic.length !== 65 || uaPublic[0] !== 4) throw new RangeError('a bad p256dh key');
	if (authSecret.length !== 16) throw new RangeError('a bad auth secret');
	if (plaintext.length > 3993) throw new RangeError('a push message is at most 3,993 octets');
	const ecdh = createECDH('prime256v1');
	if (inputs.senderPrivate) ecdh.setPrivateKey(inputs.senderPrivate);
	else ecdh.generateKeys();
	const asPublic = ecdh.getPublicKey();
	const ecdhSecret = ecdh.computeSecret(uaPublic);
	const keyInfo = Buffer.concat([Buffer.from('WebPush: info\0'), uaPublic, asPublic]);
	const ikm = hkdf(authSecret, ecdhSecret, keyInfo, 32);
	const salt = inputs.salt ?? randomBytes(16);
	const cek = hkdf(salt, ikm, Buffer.from('Content-Encoding: aes128gcm\0'), 16);
	const nonce = hkdf(salt, ikm, Buffer.from('Content-Encoding: nonce\0'), 12);
	const cipher = createCipheriv('aes-128-gcm', cek, nonce);
	const body = Buffer.concat([
		cipher.update(Buffer.concat([plaintext, Buffer.from([2])])),
		cipher.final(),
		cipher.getAuthTag()
	]);
	const rs = Buffer.alloc(4);
	rs.writeUInt32BE(4096);
	return Buffer.concat([salt, rs, Buffer.from([asPublic.length]), asPublic, body]);
}

/** A VAPID key pair: the public key uncompressed and the private key raw, both base64url. */
export interface VapidKeys {
	publicKey: string;
	privateKey: string;
}

/** A new VAPID key pair, as the host's push.env keeps it. */
export function newVapidKeys(): VapidKeys {
	const { publicKey, privateKey } = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
	const jwk = privateKey.export({ format: 'jwk' });
	const pub = publicKey.export({ format: 'jwk' });
	return {
		publicKey: b64(Buffer.concat([Buffer.from([4]), unb64(pub.x!), unb64(pub.y!)])),
		privateKey: jwk.d!
	};
}

/** The private key as a KeyObject, from its raw `d` and the public point. */
function vapidPrivate(keys: VapidKeys) {
	const point = unb64(keys.publicKey);
	if (point.length !== 65 || point[0] !== 4) throw new RangeError('a bad VAPID public key');
	return createPrivateKey({
		format: 'jwk',
		key: {
			kty: 'EC',
			crv: 'P-256',
			d: keys.privateKey,
			x: b64(point.subarray(1, 33)),
			y: b64(point.subarray(33))
		}
	});
}

/** Whether the keys are a matching P-256 pair. */
export function vapidKeysValid(keys: VapidKeys): boolean {
	try {
		const priv = vapidPrivate(keys);
		const derived = createPublicKey(priv).export({ format: 'jwk' });
		const point = unb64(keys.publicKey);
		return b64(point.subarray(1, 33)) === derived.x && b64(point.subarray(33)) === derived.y;
	} catch {
		return false;
	}
}

/**
 * The `Authorization` header for a push to `endpoint` (RFC 8292): a JWT signed with ES256
 * for the push service's origin, good for 12 hours, naming who runs the site.
 */
export function vapidAuthorization(
	endpoint: string,
	keys: VapidKeys,
	subject: string,
	now: number
): string {
	const header = b64(Buffer.from(JSON.stringify({ typ: 'JWT', alg: 'ES256' })));
	const claims = b64(
		Buffer.from(
			JSON.stringify({
				aud: new URL(endpoint).origin,
				exp: Math.floor(now) + 12 * 3600,
				sub: subject
			})
		)
	);
	const input = `${header}.${claims}`;
	const signature = sign('sha256', Buffer.from(input), {
		key: vapidPrivate(keys),
		dsaEncoding: 'ieee-p1363'
	});
	return `vapid t=${input}.${b64(signature)}, k=${keys.publicKey}`;
}
