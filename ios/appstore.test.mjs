// Tests of ios/appstore.mjs's own parts (P7.8), run by `node --test` in CI's `changes` job.
// The API itself is checked by hand with `node ios/appstore.mjs status` (CONTRIBUTING.md).

import assert from 'node:assert/strict';
import { generateKeyPairSync, verify } from 'node:crypto';
import { test } from 'node:test';

import { jwt, py } from './appstore.mjs';

test('the token is an ES256 JWT that the key pair verifies', () => {
	const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
	const pem = privateKey.export({ type: 'pkcs8', format: 'pem' });
	const claims = { iss: 'issuer', iat: 1, exp: 1101, aud: 'appstoreconnect-v1' };
	const token = jwt(claims, { alg: 'ES256', kid: 'KEY', typ: 'JWT' }, pem);
	const [header, body, signature] = token.split('.');
	assert.deepEqual(JSON.parse(Buffer.from(header, 'base64url')), { alg: 'ES256', kid: 'KEY', typ: 'JWT' });
	assert.deepEqual(JSON.parse(Buffer.from(body, 'base64url')), claims);
	const raw = Buffer.from(signature, 'base64url');
	assert.equal(raw.length, 64, 'r || s, 32 bytes each, as JWS wants');
	const signed = Buffer.from(`${header}.${body}`);
	assert.ok(verify('sha256', signed, { key: publicKey, dsaEncoding: 'ieee-p1363' }, raw));
	assert.ok(!verify('sha256', Buffer.from(`${header}.x${body}`), { key: publicKey, dsaEncoding: 'ieee-p1363' }, raw));
});

test('values print as the Python script printed them', () => {
	assert.equal(py(true), 'True');
	assert.equal(py(false), 'False');
	assert.equal(py(null), 'None');
	assert.equal(py(undefined), 'None');
	assert.equal(py('FREQUENT_OR_INTENSE'), 'FREQUENT_OR_INTENSE');
	assert.equal(py([]), '[]');
	assert.equal(py(['COMPLETE', 'UPLOAD_COMPLETE']), "['COMPLETE', 'UPLOAD_COMPLETE']");
});
