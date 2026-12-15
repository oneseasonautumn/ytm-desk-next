// Run manually on Windows. The test shows a short click-through overlay.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createInterface } from 'node:readline';
import { setTimeout as sleep } from 'node:timers/promises';
import assert from 'node:assert/strict';

const path = process.argv[2] || './platform/gpui-overlay/target/release/ytm-lyrics-gpui.exe';
const child = spawn(path, ['--stdin', '--frame-stats'], { windowsHide: true });
const replies = createInterface({ input: child.stdout })[Symbol.asyncIterator]();
const exited = once(child, 'exit');
let diagnostics = '';
child.stderr.on('data', b => diagnostics += b);
const packet = {
  title: 'Preview', artist: 'Test', rect: [32, 80, 900, 220],
  config: { fontSize: 32, opacity: 70, bgOpacity: 0, color: '#ffffff', align: 'center',
    layout: 'horizontal', showTranslation: true, showRomanization: true },
  synced: true, playing: true, position: 0, rate: 1, epoch: 1,
  lines: [{ time: 0, text: '星の光をたどって', romanization: 'Hoshi no hikari o tadotte', translation: '循着星光前行' }]
};
function send(patch) {
  Object.assign(packet, patch);
  child.stdin.write(JSON.stringify(packet) + '\n');
  delete packet.lines;
}
async function expect(patch, expected) {
  const start = performance.now();
  send(patch);
  assert.equal((await replies.next()).value, expected);
  console.log(expected, (performance.now() - start).toFixed(1), 'ms');
}
const timeout = setTimeout(() => child.kill(), 15000);
try {
  await expect({}, 'READY 1');
  await sleep(1150);
  await expect({ probe: 1 }, 'PAINT 1');
  for (let i = 2; i <= 6; i++) {
    send({ parked: true, probe: 0 });
    await sleep(160);
    await expect({ parked: false, epoch: i, playing: i % 2 === 0, position: i / 2 }, 'READY ' + i);
    for (let n = 0; n < 100; n++) send({ position: n / 40 });
    await expect({ probe: i }, 'PAINT ' + i);
    await sleep(150);
  }
  child.stdin.end();
  assert.equal((await exited)[0], 0);
  assert.match(diagnostics, /intercepts=false/);
  assert.doesNotMatch(diagnostics, /intercepts=true|visible=false|panicked/);
  console.log(diagnostics.trim());
} finally {
  clearTimeout(timeout);
  if (child.exitCode == null) child.kill();
}
