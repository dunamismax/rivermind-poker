// The native voice media check's server (P8.2): a mediasoup Router with the
// voice service's codecs, driven over plain HTTP by the app's native media test
// (ios/voice/swift, NativeMediaTests), with no signalling, group or token in
// the way. Every producer is also consumed by a DirectTransport, as the keyless
// listener of tap-server.ts is, and each packet's payload is opened here with
// the site's own SFrame (src/lib/voice/sframe.ts) and the check's fixed key: a
// frame the app sealed must open in TypeScript, and none may arrive unsealed.
// It is only ever run from the source by ios/voice/test.sh: nothing bundles,
// builds or deploys it.
//
//   PORT=4398 node voice/check/native-media-server.ts
//
// GET /router                         the Router's RTP capabilities, without audio levels
// POST /transport {direction}         a WebRtcTransport on 127.0.0.1
// POST /connect {transport, dtlsParameters}
// POST /produce {transport, rtpParameters}  -> {producer}; refused with audio levels
// POST /consume {transport, producer, rtpCapabilities} -> {consumer, producer, rtpParameters}
// POST /resume {consumer}
// GET /tap                            what the keyless listener saw and opened
import { createServer, type IncomingMessage } from 'node:http';
import { createWorker, type types as ms } from 'mediasoup';
import { AUDIO_LEVEL_URI, MEDIA_CODECS } from '../../src/lib/server/voice/media.ts';
import {
	LAYOUT,
	decodeHeader,
	deriveFrameKey,
	importBaseKey,
	kidOf,
	open,
	type FrameKey
} from '../../src/lib/voice/sframe.ts';

// The check's key: the bytes 0 to 15 as the epoch's SFrame base key, sender 3
// at epoch 1, as NativeMediaTests seals with.
export const CHECK_BASE_KEY = Uint8Array.from({ length: 16 }, (_, n) => n);
export const CHECK_SENDER = 3;
export const CHECK_EPOCH = 1n;

type Tap = {
	producer: string;
	packets: number;
	opened: number;
	failed: number;
	// Payloads with no SFrame header this key could name.
	unsealed: number;
	// Packets with any RTP header extension (mid, transport-wide-cc); audio
	// levels are refused at /produce, as the voice service refuses them.
	withHeaderExtensions: number;
	// The first few opened frames, as hex, for a person reading a failure.
	samples: string[];
};

function payloadOf(packet: Uint8Array): { payload: Uint8Array; extension: boolean } {
	const view = new DataView(packet.buffer, packet.byteOffset, packet.byteLength);
	let offset = 12 + (packet[0] & 0x0f) * 4;
	const extension = (packet[0] & 0x10) !== 0;
	if (extension) offset += 4 + view.getUint16(offset + 2) * 4;
	const end = packet[0] & 0x20 ? packet.length - packet[packet.length - 1] : packet.length;
	return { payload: packet.subarray(offset, end), extension };
}

async function body(request: IncomingMessage): Promise<Record<string, unknown>> {
	let text = '';
	for await (const chunk of request) text += chunk;
	return text ? JSON.parse(text) : {};
}

const worker = await createWorker({ logLevel: 'warn' });
const router = await worker.createRouter({ mediaCodecs: MEDIA_CODECS });
const direct = await router.createDirectTransport();
const transports = new Map<string, ms.WebRtcTransport>();
const consumers = new Map<string, ms.Consumer>();
const taps = new Map<string, Tap>();
const kid = kidOf(LAYOUT, CHECK_SENDER, CHECK_EPOCH);
const frameKey: FrameKey = await deriveFrameKey(
	await importBaseKey(CHECK_BASE_KEY),
	kid,
	'decrypt'
);

async function tap(producer: ms.Producer): Promise<void> {
	const consumer = await direct.consume({
		producerId: producer.id,
		rtpCapabilities: router.rtpCapabilities
	});
	const seen: Tap = {
		producer: producer.id,
		packets: 0,
		opened: 0,
		failed: 0,
		unsealed: 0,
		withHeaderExtensions: 0,
		samples: []
	};
	taps.set(producer.id, seen);
	consumer.on('rtp', (packet) => {
		const { payload, extension } = payloadOf(new Uint8Array(packet));
		seen.packets += 1;
		if (extension) seen.withHeaderExtensions += 1;
		const header = decodeHeader(payload);
		if (header === null || header.kid !== kid) {
			seen.unsealed += 1;
			return;
		}
		open(frameKey, header, payload).then(
			(frame) => {
				seen.opened += 1;
				if (seen.samples.length < 3) seen.samples.push(Buffer.from(frame).toString('hex'));
			},
			() => {
				seen.failed += 1;
			}
		);
	});
}

const routes: Record<string, (input: Record<string, unknown>) => Promise<unknown>> = {
	'GET /router': async () => ({
		...router.rtpCapabilities,
		headerExtensions: router.rtpCapabilities.headerExtensions?.filter(
			({ uri }) => uri !== AUDIO_LEVEL_URI
		)
	}),
	'POST /transport': async () => {
		const transport = await router.createWebRtcTransport({
			listenInfos: [{ protocol: 'udp', ip: '127.0.0.1' }],
			enableUdp: true
		});
		transports.set(transport.id, transport);
		return {
			id: transport.id,
			iceParameters: transport.iceParameters,
			iceCandidates: transport.iceCandidates,
			dtlsParameters: transport.dtlsParameters
		};
	},
	'POST /connect': async (input) => {
		await transports
			.get(input.transport as string)!
			.connect({ dtlsParameters: input.dtlsParameters as ms.DtlsParameters });
		return {};
	},
	'POST /produce': async (input) => {
		const rtpParameters = input.rtpParameters as ms.RtpParameters;
		if (rtpParameters.headerExtensions?.some(({ uri }) => uri === AUDIO_LEVEL_URI)) {
			throw new Error('a producer may not send audio levels');
		}
		const producer = await transports
			.get(input.transport as string)!
			.produce({ kind: 'audio', rtpParameters });
		await tap(producer);
		return { producer: producer.id };
	},
	'POST /consume': async (input) => {
		const consumer = await transports.get(input.transport as string)!.consume({
			producerId: input.producer as string,
			rtpCapabilities: input.rtpCapabilities as ms.RtpCapabilities,
			paused: true
		});
		consumers.set(consumer.id, consumer);
		return {
			consumer: consumer.id,
			producer: consumer.producerId,
			rtpParameters: consumer.rtpParameters
		};
	},
	'POST /resume': async (input) => {
		await consumers.get(input.consumer as string)!.resume();
		return {};
	},
	'GET /tap': async () => [...taps.values()]
};

const port = Number(process.env.PORT ?? 4398);
createServer(async (request, response) => {
	const route = routes[`${request.method} ${request.url}`];
	try {
		if (!route) throw new Error(`no route ${request.method} ${request.url}`);
		const answer = await route(await body(request));
		response.writeHead(200, { 'content-type': 'application/json' });
		response.end(JSON.stringify(answer));
	} catch (error) {
		response.writeHead(400, { 'content-type': 'application/json' });
		response.end(JSON.stringify({ error: String(error) }));
	}
}).listen(port, '127.0.0.1', () => console.log(`native media check server on 127.0.0.1:${port}`));
