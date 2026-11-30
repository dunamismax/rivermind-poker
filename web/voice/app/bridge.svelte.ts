// The iPhone app's table voice (P5D.10, D-24): the site's own TableVoice
// (src/lib/nl/voice.svelte.ts) over VoiceRoom, in a web view the person never
// sees. The app hands it the table and the guest's relations as protocol v2
// JSON (`rivermind.update`), and each tap as a command (`rivermind.command`);
// the page posts what the table shows of voice to the app's `voice` handler
// whenever it changes. Nothing here decides anything TableVoice does not
// decide on the site, so voice in the app behaves as it does in a browser.
//
// The page is served from the app's own files (`rivermind-voice://app/`), never
// fetched from the site. Its `fetch('/api/…')` calls go to the app, which makes
// them with the guest's session; voice signalling goes to the server the app
// plays on, named by `?server=`.
import { TableVoice, type Quality, type SeatVoice } from '../../src/lib/nl/voice.svelte.ts';
import type { RelationItem, TableView } from '../../src/lib/protocol-v2.ts';
import type { Bitrate, VoiceChoice } from '../../src/lib/voice/settings.ts';

// What the app's native screens show: TableVoice's own fields, and each seat's voice.
export type VoiceState = {
	phase: TableVoice['phase'];
	offered: boolean;
	mode: 'talk' | 'listen';
	inVoice: boolean;
	live: boolean;
	speakingSelf: boolean;
	selfMuted: boolean;
	deafened: boolean;
	talking: boolean;
	pushToTalk: boolean;
	micProblem: string | null;
	denoiseProblem: string | null;
	failure: string | null;
	code: string[] | null;
	strangers: boolean;
	silencedUntil: number | null;
	quality: Quality | null;
	needsGesture: boolean;
	announcement: string;
	notice: string | null;
	denoise: boolean;
	bitrate: Bitrate;
	// The voice card asks at every table, rather than doing what it was told last (P5D.13).
	ask: boolean;
	// Each voice from its seat's side of the table.
	spatial: boolean;
	seats: (SeatVoice & { seat: number; ref: string })[];
};

export type Command =
	| { name: 'choose'; choice: VoiceChoice }
	| { name: 'offer' | 'leave' | 'speak' | 'listenOnly' | 'resumeSound' }
	| { name: 'toggleSelfMute' | 'toggleDeafen' | 'press' | 'release' }
	| { name: 'toggleMute'; ref: string }
	| { name: 'setVolume'; ref: string; volume: number }
	| { name: 'setPushToTalk' | 'setDenoise' | 'setAsk' | 'setSpatial'; value: boolean }
	| { name: 'setBitrate'; value: Bitrate }
	| { name: 'vectors' | 'diagnostics' };

type Handler = { postMessage(message: unknown): void };

declare global {
	interface Window {
		rivermind: {
			update(view: TableView, relations: RelationItem[]): void;
			command(command: Command): void;
		};
		webkit?: { messageHandlers?: { voice?: Handler } };
	}
}

type AudioSessionType =
	'auto' | 'playback' | 'transient' | 'transient-solo' | 'ambient' | 'play-and-record';
type BrowserAudioSession = EventTarget & {
	type: AudioSessionType;
	readonly state?: 'inactive' | 'active' | 'interrupted';
};

const audioSession = (navigator as Navigator & { audioSession?: BrowserAudioSession }).audioSession;
let wantMic: boolean | null = null;
let interruptionSent = false;

function setAudioSession(type: AudioSessionType): void {
	if (!audioSession || audioSession.type === type) return;
	try {
		audioSession.type = type;
	} catch {
		// WebKit builds without this session type keep their own default.
	}
}

const server = new URL(
	new URLSearchParams(location.search).get('server') ?? 'https://rivermindpoker.com'
);
const post = (message: unknown) => window.webkit?.messageHandlers?.voice?.postMessage(message);

function notifyInterrupted(): void {
	if (document.hidden || interruptionSent) return;
	if (!voice.inVoice && voice.phase !== 'joining') return;
	interruptionSent = true;
	post({ kind: 'interrupted' });
}

const voice = new TableVoice({
	at: { protocol: server.protocol, host: server.host },
	autoplay: true
});

audioSession?.addEventListener('statechange', () => {
	if (audioSession.state === 'interrupted') notifyInterrupted();
});

let view = $state<TableView | null>(null);

function stateOf(): VoiceState {
	const mine = view?.you.seat ?? null;
	const seats: VoiceState['seats'] = [];
	for (const seat of view?.seats ?? []) {
		if (!seat?.ref || seat.kind !== 'human') continue;
		const shown = voice.seat(seat.seat, seat.ref, seat.seat === mine);
		if (shown) seats.push({ seat: seat.seat, ref: seat.ref, ...shown });
	}
	return {
		phase: voice.phase,
		offered: voice.offered,
		mode: voice.mode,
		inVoice: voice.inVoice,
		live: voice.live,
		speakingSelf: voice.speakingSelf,
		selfMuted: voice.selfMuted,
		deafened: voice.deafened,
		talking: voice.talking,
		pushToTalk: voice.settings.pushToTalk,
		micProblem: voice.micProblem,
		denoiseProblem: voice.denoiseProblem,
		failure: voice.failure,
		code: voice.code,
		strangers: voice.strangers,
		silencedUntil: voice.silencedUntil,
		quality: voice.quality,
		needsGesture: voice.needsGesture,
		announcement: voice.announcement,
		notice: voice.notice,
		denoise: voice.settings.denoise,
		bitrate: voice.settings.bitrate,
		ask: voice.settings.ask,
		spatial: voice.settings.spatial,
		seats
	};
}

window.rivermind = {
	update(next, relations) {
		view = next;
		voice.update(next, relations);
	},
	command(command) {
		switch (command.name) {
			case 'choose':
				if (command.choice === 'join') {
					wantMic = true;
					setAudioSession('play-and-record');
				} else if (command.choice === 'listen') {
					wantMic = false;
					setAudioSession('playback');
				} else {
					wantMic = null;
					setAudioSession('auto');
				}
				return voice.choose(command.choice);
			case 'speak':
				wantMic = true;
				setAudioSession('play-and-record');
				return voice.speak();
			case 'listenOnly':
				wantMic = false;
				setAudioSession('playback');
				return voice.listenOnly();
			case 'leave':
				wantMic = null;
				setAudioSession('auto');
				return voice.leave();
			case 'toggleMute':
				return voice.toggleMute(command.ref);
			case 'setVolume':
				return voice.setVolume(command.ref, command.volume);
			case 'setPushToTalk':
				return voice.set('pushToTalk', command.value);
			case 'setDenoise':
				return voice.set('denoise', command.value);
			case 'setBitrate':
				return voice.set('bitrate', command.value);
			case 'setAsk':
				return voice.set('ask', command.value);
			case 'setSpatial':
				return voice.set('spatial', command.value);
			case 'vectors':
				// RFC 9605's vectors in this page, as the voice checks' page runs them (a debug
				// build's UI tests ask): loaded only when asked for.
				return void import('../../src/lib/voice/sframe-vectors.ts')
					.then(({ checkVectors }) => checkVectors())
					.then((check) => post({ kind: 'vectors', check }))
					.catch((error) => post({ kind: 'vectors', error: String(error) }));
			case 'diagnostics':
				// What this page hears of each stream (a debug build's UI tests ask, to check
				// what deafen, a person's mute and their volume do): never a key.
				return post({ kind: 'diagnostics', heard: voice.diagnostics().heard });
			default:
				return voice[command.name]();
		}
	}
};

// Every change TableVoice makes reaches the app as one message, at most one a
// frame. The microphone's level, which moves every 100 ms, goes on its own, and
// only while the panel's meter can show it: in voice, with the microphone.
$effect.root(() => {
	let queued: number | null = null;
	$effect(() => {
		const state = $state.snapshot(stateOf());
		if (queued !== null) cancelAnimationFrame(queued);
		queued = requestAnimationFrame(() => {
			queued = null;
			post({ kind: 'state', state });
		});
	});
	let last = -1;
	$effect(() => {
		const level = voice.inVoice && voice.mode === 'talk' ? voice.level : 0;
		if (level === last) return;
		last = level;
		post({ kind: 'level', level });
	});
	// WebKit owns voice's AVAudioSession in its GPU process; mirror the active
	// mode into `navigator.audioSession` and release it when voice ends.
	$effect(() => {
		const active = voice.inVoice || voice.phase === 'joining';
		if (!active) {
			wantMic = null;
			interruptionSent = false;
			setAudioSession('auto');
			return;
		}
		const talking =
			voice.mode === 'talk' ||
			(voice.phase === 'joining' && (wantMic ?? voice.settings.choice === 'join'));
		setAudioSession(talking ? 'play-and-record' : 'playback');
	});
});

addEventListener('error', (event) => post({ kind: 'error', message: String(event.message) }));
addEventListener('unhandledrejection', (event) =>
	post({ kind: 'error', message: String(event.reason) })
);
post({ kind: 'ready' });
