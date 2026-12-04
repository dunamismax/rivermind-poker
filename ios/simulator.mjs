// The iOS Simulator lookups the app's scripts share (test.sh, screenshots.sh, crossplay.sh,
// voice-crossplay.sh), read from `xcrun simctl list -j`. Plain Node, no packages (P7.8).
//
//     node ios/simulator.mjs udid NAME    the udid of the available iOS simulator called NAME, or nothing
//     node ios/simulator.mjs runtime      the identifier of the newest available iOS runtime

import { execFileSync } from 'node:child_process';

const simctl = (what) => JSON.parse(execFileSync('xcrun', ['simctl', 'list', '-j', what, 'available'], { encoding: 'utf8' }));

/** The udid of the first device called `name` on an iOS runtime, from simctl's `devices` list. */
export function udid(list, name) {
	for (const [runtime, devices] of Object.entries(list.devices)) {
		if (!runtime.includes('iOS')) continue;
		const device = devices.find((d) => d.name === name);
		if (device) return device.udid;
	}
	return undefined;
}

/** The newest available iOS runtime's identifier, by version number, from simctl's `runtimes` list. */
export function newestRuntime(list, deviceType) {
	const parts = (r) => r.version.split('.').map(Number);
	let ios = list.runtimes.filter((r) => r.platform === 'iOS' && r.isAvailable);
	if (deviceType) {
		const matching = ios.filter((r) => r.supportedDeviceTypes?.some((d) => d.identifier === deviceType));
		if (matching.length) ios = matching;
	}
	ios.sort((a, b) => {
		const [x, y] = [parts(a), parts(b)];
		for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) - (y[i] ?? 0);
		return (a.supportedDeviceTypes?.length ?? 0) - (b.supportedDeviceTypes?.length ?? 0);
	});
	if (!ios.length) throw new Error('no iOS runtime is installed');
	return ios.at(-1).identifier;
}

if (import.meta.main) {
	const [what, name] = process.argv.slice(2);
	if (what === 'udid' && name) {
		const found = udid(simctl('devices'), name);
		if (found) console.log(found);
	} else if (what === 'runtime') {
		console.log(newestRuntime(simctl('runtimes'), name));
	} else {
		console.error('usage: node ios/simulator.mjs udid NAME | runtime [DEVICE_TYPE]');
		process.exit(64);
	}
}
