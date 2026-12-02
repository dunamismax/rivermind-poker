// The App Store listing and submission of the iPhone app (P5D.17), through the App Store
// Connect API with the owner's key, never the Apple ID signed in to Xcode (CONTRIBUTING.md).
// Plain JavaScript with no packages, run by Node (P7.8; it was ios/appstore.py, a uv script).
//
//     node ios/appstore.mjs status            what App Store Connect has for the version being prepared
//     node ios/appstore.mjs version 1.0.1     make (or rename) the version being prepared
//     node ios/appstore.mjs listing           send ios/AppStore/metadata (and what's new) to it
//     node ios/appstore.mjs screenshots       upload ios/AppStore/screenshots, replacing the version's
//     node ios/appstore.mjs build 9           attach build 9 once App Store Connect has processed it
//     node ios/appstore.mjs submit            submit the version to App Review
//
// The key is RIVERMIND_ASC_KEY_ID and RIVERMIND_ASC_ISSUER, its .p8 in
// ~/.appstoreconnect/private_keys/, as for `ios/release.sh upload`. The privacy label (App Privacy)
// is not in the API: the owner answers it on the website once (docs/ios.md has the answers). The
// App Review contact (a name, a phone number and an email Apple may call about the review) is the
// owner's and never in the repository: `listing` reads it from CONTACT, a JSON object with
// firstName, lastName, phone ("+1 …") and email, and `status` says whether Apple still lacks it.

import { createHash, createPrivateKey, sign } from 'node:crypto';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const USAGE = `usage:
    node ios/appstore.mjs status            what App Store Connect has for the version being prepared
    node ios/appstore.mjs version 1.0.1     make (or rename) the version being prepared
    node ios/appstore.mjs listing           send ios/AppStore/metadata (and what's new) to it
    node ios/appstore.mjs screenshots       upload ios/AppStore/screenshots, replacing the version's
    node ios/appstore.mjs build 9           attach build 9 once App Store Connect has processed it
    node ios/appstore.mjs submit            submit the version to App Review`;

const APP = '6840760635'; // RiverMind Poker: Hold’em, com.rivermindpoker.app
const API = 'https://api.appstoreconnect.apple.com';
const HERE = dirname(fileURLToPath(import.meta.url));
const METADATA = join(HERE, 'AppStore', 'metadata');
const SCREENSHOTS = join(HERE, 'AppStore', 'screenshots', 'en-US');
// The 6.9-inch iPhone's 1320 × 2868 and the 13-inch iPad's 2064 × 2752 (ios/screenshots.sh).
const DISPLAYS = { APP_IPHONE_67: SCREENSHOTS, APP_IPAD_PRO_3GEN_129: join(SCREENSHOTS, 'ipad') };
const CONTACT = join(homedir(), '.config', 'rivermind-poker', 'review-contact.json');
const EDITABLE = new Set(['PREPARE_FOR_SUBMISSION', 'DEVELOPER_REJECTED', 'REJECTED', 'METADATA_REJECTED']);

/** Says why and stops, as Python's sys.exit(message) did. */
function exit(message) {
	console.error(message);
	process.exit(1);
}

const base64url = (data) => Buffer.from(data).toString('base64url');

/** An ES256 JSON Web Token for App Store Connect: header and claims signed with the .p8 key. */
export function jwt(claims, header, pem) {
	const input = `${base64url(JSON.stringify(header))}.${base64url(JSON.stringify(claims))}`;
	// JWS wants the raw r || s signature (IEEE P1363), not DER.
	const signature = sign('sha256', Buffer.from(input), { key: createPrivateKey(pem), dsaEncoding: 'ieee-p1363' });
	return `${input}.${base64url(signature)}`;
}

function token() {
	const keyId = process.env.RIVERMIND_ASC_KEY_ID;
	const issuer = process.env.RIVERMIND_ASC_ISSUER;
	if (!keyId || !issuer) exit('Set RIVERMIND_ASC_KEY_ID and RIVERMIND_ASC_ISSUER (CONTRIBUTING.md)');
	const pem = readFileSync(join(homedir(), '.appstoreconnect', 'private_keys', `AuthKey_${keyId}.p8`), 'utf8');
	const now = Math.floor(Date.now() / 1000);
	const claims = { iss: issuer, iat: now, exp: now + 1100, aud: 'appstoreconnect-v1' };
	return jwt(claims, { alg: 'ES256', kid: keyId, typ: 'JWT' }, pem);
}

async function call(method, path, body) {
	const url = path.startsWith('https://') ? path : API + path;
	const response = await fetch(url, {
		method,
		headers: { Authorization: `Bearer ${token()}`, 'Content-Type': 'application/json' },
		body: body === undefined ? undefined : JSON.stringify(body)
	});
	const text = await response.text();
	if (!response.ok) exit(`${method} ${path}: ${response.status} ${text.slice(0, 20000)}`);
	return text ? JSON.parse(text) : {};
}

async function every(path) {
	const items = [];
	let url = path;
	while (url) {
		const page = await call('GET', url);
		items.push(...page.data);
		url = page.links?.next;
	}
	return items;
}

function text(...parts) {
	const path = join(METADATA, ...parts);
	return existsSync(path) ? readFileSync(path, 'utf8').trim() : null;
}

/** A value as Python's print showed it, so the output reads as it did (True, None, ['A', 'B']). */
export function py(value) {
	if (value === null || value === undefined) return 'None';
	if (value === true) return 'True';
	if (value === false) return 'False';
	if (Array.isArray(value)) return `[${value.map((v) => (typeof v === 'string' ? `'${v}'` : py(v))).join(', ')}]`;
	return String(value);
}

async function editableVersions() {
	const versions = (await call('GET', `/v1/apps/${APP}/appStoreVersions?filter[platform]=IOS&limit=10`)).data;
	return versions.filter((v) => EDITABLE.has(v.attributes.appStoreState));
}

/** The version being prepared: the one App Store Connect lets us edit. */
async function version() {
	const editable = await editableVersions();
	if (!editable.length) exit('No version is being prepared: make one with `version X.Y.Z`');
	return editable[0];
}

async function localization(versionId) {
	const found = (await call('GET', `/v1/appStoreVersions/${versionId}/appStoreVersionLocalizations`)).data;
	return found.find((item) => item.attributes.locale === 'en-US');
}

async function appInfo() {
	const infos = (await call('GET', `/v1/apps/${APP}/appInfos`)).data;
	return infos.length > 1 ? infos.find((i) => i.attributes.state !== 'READY_FOR_DISTRIBUTION') : infos[0];
}

async function status() {
	const v = await version();
	const attributes = v.attributes;
	console.log(`version ${attributes.versionString}: ${attributes.appStoreState}, released ${attributes.releaseType}`);
	const build = (await call('GET', `/v1/appStoreVersions/${v.id}/build`)).data;
	console.log('build:', build ? build.attributes.version : 'none attached');
	const loc = await localization(v.id);
	const complete = ['description', 'keywords', 'supportUrl'].every((k) => loc.attributes[k]);
	console.log('listing:', complete ? 'complete' : 'incomplete');
	const sets = (await call('GET', `/v1/appStoreVersionLocalizations/${loc.id}/appScreenshotSets`)).data;
	for (const display of Object.keys(DISPLAYS)) {
		const ids = sets.filter((s) => s.attributes.screenshotDisplayType === display).map((s) => s.id);
		const shots = ids.length ? await every(`/v1/appScreenshotSets/${ids[0]}/appScreenshots`) : [];
		const states = [...new Set(shots.map((s) => s.attributes.assetDeliveryState.state))].sort();
		console.log(`screenshots ${display}: ${shots.length} ${py(states)}`);
	}
	const detail = (await call('GET', `/v1/appStoreVersions/${v.id}/appStoreReviewDetail`)).data;
	const contact =
		detail && ['contactFirstName', 'contactLastName', 'contactPhone', 'contactEmail'].every((k) => detail.attributes[k]);
	console.log('App Review contact:', contact ? 'set' : `MISSING (the owner's, in ${CONTACT}, then \`listing\`)`);
	const off = (await every(`/v2/appAvailabilities/${APP}/territoryAvailabilities?limit=200&include=territory`))
		.filter((t) => !t.attributes.available)
		.map((t) => t.relationships.territory.data.id);
	console.log('not available in:', off.join(', ') || 'nowhere left out (France should be: Q-19)');
	console.log('App Privacy: not in the API; the owner answers it on the website (docs/ios.md)');
	const rating = (await call('GET', `/v1/appInfos/${(await appInfo()).id}/ageRatingDeclaration`)).data.attributes;
	console.log('simulated gambling:', py(rating.gamblingSimulated), '· voice (messaging):', py(rating.messagingAndChat));
}

async function makeVersion(number) {
	const editable = await editableVersions();
	if (editable.length) {
		const v = editable[0];
		await call('PATCH', `/v1/appStoreVersions/${v.id}`, {
			data: { type: 'appStoreVersions', id: v.id, attributes: { versionString: number } }
		});
	} else {
		await call('POST', '/v1/appStoreVersions', {
			data: {
				type: 'appStoreVersions',
				attributes: { platform: 'IOS', versionString: number, releaseType: 'AFTER_APPROVAL' },
				relationships: { app: { data: { type: 'apps', id: APP } } }
			}
		});
	}
	console.log('preparing', number);
}

async function listing() {
	const v = await version();
	const loc = await localization(v.id);
	const attributes = {
		description: text('en-US', 'description.txt'),
		keywords: text('en-US', 'keywords.txt'),
		marketingUrl: text('en-US', 'marketing_url.txt'),
		promotionalText: text('en-US', 'promotional_text.txt'),
		supportUrl: text('en-US', 'support_url.txt')
	};
	// What's new is refused on a first release and wanted on every later one.
	const released = (await call('GET', `/v1/apps/${APP}/appStoreVersions?limit=10`)).data.some(
		(x) => x.attributes.appStoreState === 'READY_FOR_SALE'
	);
	if (released) attributes.whatsNew = text('en-US', 'release_notes.txt');
	await call('PATCH', `/v1/appStoreVersionLocalizations/${loc.id}`, {
		data: { type: 'appStoreVersionLocalizations', id: loc.id, attributes }
	});
	const info = await appInfo();
	const infoLoc = (await call('GET', `/v1/appInfos/${info.id}/appInfoLocalizations`)).data.find(
		(i) => i.attributes.locale === 'en-US'
	);
	await call('PATCH', `/v1/appInfoLocalizations/${infoLoc.id}`, {
		data: {
			type: 'appInfoLocalizations',
			id: infoLoc.id,
			attributes: { subtitle: text('en-US', 'subtitle.txt'), privacyPolicyUrl: text('en-US', 'privacy_url.txt') }
		}
	});
	const review = { notes: text('review', 'notes.txt'), demoAccountRequired: false };
	const hasContact = existsSync(CONTACT);
	if (hasContact) {
		const contact = JSON.parse(readFileSync(CONTACT, 'utf8'));
		for (const k of ['firstName', 'lastName', 'phone', 'email']) review[`contact${k[0].toUpperCase()}${k.slice(1)}`] = contact[k];
	}
	const detail = (await call('GET', `/v1/appStoreVersions/${v.id}/appStoreReviewDetail`)).data;
	if (!detail) {
		await call('POST', '/v1/appStoreReviewDetails', {
			data: {
				type: 'appStoreReviewDetails',
				attributes: review,
				relationships: { appStoreVersion: { data: { type: 'appStoreVersions', id: v.id } } }
			}
		});
	} else if (hasContact || detail.attributes.contactPhone) {
		// Apple refuses a change to the review details that leaves the contact empty.
		await call('PATCH', `/v1/appStoreReviewDetails/${detail.id}`, {
			data: { type: 'appStoreReviewDetails', id: detail.id, attributes: review }
		});
	} else {
		console.log(`review notes not sent: Apple wants the App Review contact first (${CONTACT})`);
	}
	console.log('listing sent for', v.attributes.versionString);
}

async function screenshots() {
	const loc = await localization((await version()).id);
	const found = (await call('GET', `/v1/appStoreVersionLocalizations/${loc.id}/appScreenshotSets`)).data;
	const sets = Object.fromEntries(found.map((s) => [s.attributes.screenshotDisplayType, s.id]));
	for (const [display, folder] of Object.entries(DISPLAYS)) {
		let setId;
		if (display in sets) {
			for (const old of await every(`/v1/appScreenshotSets/${sets[display]}/appScreenshots`)) {
				await call('DELETE', `/v1/appScreenshots/${old.id}`);
			}
			setId = sets[display];
		} else {
			setId = (
				await call('POST', '/v1/appScreenshotSets', {
					data: {
						type: 'appScreenshotSets',
						attributes: { screenshotDisplayType: display },
						relationships: { appStoreVersionLocalization: { data: { type: 'appStoreVersionLocalizations', id: loc.id } } }
					}
				})
			).data.id;
		}
		const names = readdirSync(folder).filter((name) => name.endsWith('.png')).sort();
		for (const name of names) {
			const data = readFileSync(join(folder, name));
			const shot = (
				await call('POST', '/v1/appScreenshots', {
					data: {
						type: 'appScreenshots',
						attributes: { fileName: name, fileSize: data.length },
						relationships: { appScreenshotSet: { data: { type: 'appScreenshotSets', id: setId } } }
					}
				})
			).data;
			for (const op of shot.attributes.uploadOperations) {
				const headers = Object.fromEntries(op.requestHeaders.map((h) => [h.name, h.value]));
				const part = data.subarray(op.offset, op.offset + op.length);
				const response = await fetch(op.url, { method: op.method, headers, body: part });
				if (!response.ok) exit(`${op.method} ${op.url}: ${response.status} ${(await response.text()).slice(0, 20000)}`);
			}
			await call('PATCH', `/v1/appScreenshots/${shot.id}`, {
				data: {
					type: 'appScreenshots',
					id: shot.id,
					attributes: { uploaded: true, sourceFileChecksum: createHash('md5').update(data).digest('hex') }
				}
			});
			console.log('uploaded', display, name);
		}
	}
}

async function attach(number) {
	const v = await version();
	const builds = (await call('GET', `/v1/builds?filter[app]=${APP}&filter[version]=${number}&include=preReleaseVersion`)).data;
	if (!builds.length) exit(`App Store Connect has no build ${number} yet`);
	const build = builds[0];
	if (build.attributes.processingState !== 'VALID') {
		exit(`build ${number} is ${build.attributes.processingState}: wait for VALID`);
	}
	await call('PATCH', `/v1/appStoreVersions/${v.id}/relationships/build`, { data: { type: 'builds', id: build.id } });
	console.log(`build ${number} attached to ${v.attributes.versionString}`);
}

async function submit() {
	const v = await version();
	const open = (
		await call('GET', `/v1/reviewSubmissions?filter[app]=${APP}&filter[platform]=IOS&filter[state]=READY_FOR_REVIEW`)
	).data;
	const submission = open.length
		? open[0]
		: (
				await call('POST', '/v1/reviewSubmissions', {
					data: {
						type: 'reviewSubmissions',
						attributes: { platform: 'IOS' },
						relationships: { app: { data: { type: 'apps', id: APP } } }
					}
				})
			).data;
	const items = (await call('GET', `/v1/reviewSubmissions/${submission.id}/items`)).data;
	if (!items.length) {
		await call('POST', '/v1/reviewSubmissionItems', {
			data: {
				type: 'reviewSubmissionItems',
				relationships: {
					reviewSubmission: { data: { type: 'reviewSubmissions', id: submission.id } },
					appStoreVersion: { data: { type: 'appStoreVersions', id: v.id } }
				}
			}
		});
	}
	const done = await call('PATCH', `/v1/reviewSubmissions/${submission.id}`, {
		data: { type: 'reviewSubmissions', id: submission.id, attributes: { submitted: true } }
	});
	console.log(`${v.attributes.versionString} submitted: ${done.data.attributes.state}`);
}

if (import.meta.main) {
	const args = process.argv.slice(2);
	const commands = { status, listing, screenshots, submit };
	if (args.length === 1 && Object.hasOwn(commands, args[0])) await commands[args[0]]();
	else if (args.length === 2 && args[0] === 'version') await makeVersion(args[1]);
	else if (args.length === 2 && args[0] === 'build') await attach(args[1]);
	else exit(USAGE);
}
