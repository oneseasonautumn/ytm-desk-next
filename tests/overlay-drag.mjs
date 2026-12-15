// Exercise the actual pointer handlers without a WebView or a live music session.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const source = readFileSync(new URL('../static/overlay.js', import.meta.url), 'utf8');
const handlers = source.slice(source.indexOf('function attachDrag('), source.indexOf('  const overlayDrag ='));
const flush = () => new Promise(resolve => setImmediate(resolve));

function editor(native = true, editing = true) {
  const calls = [], frames = new Map(), events = {};
  let cursor = 0, captured, edge;
  const element = {
    addEventListener: (name, fn) => { events[name] = fn; },
    setPointerCapture: id => { captured = id; },
    hasPointerCapture: id => captured === id,
    releasePointerCapture: () => { captured = null; }
  };
  const drag = vm.runInNewContext(handlers + '\nattachDrag(element)', {
    element, state: { editing },
    window: { __ytmOverlaySetEdge: (_, vp) => { edge = vp; } },
    requestAnimationFrame(fn) { frames.set(++cursor, fn); return cursor; },
    cancelAnimationFrame(id) { frames.delete(id); },
    async invoke(name, { phase }) {
      assert.equal(name, 'overlay_drag');
      calls.push(phase);
      if (phase === 'end') return { top: 39 };
      return { native: native && phase === 'mouse' };
    }
  });
  const fire = (name, type = 'mouse', blocked = false) => events[name]({
    pointerType: type, button: 0, pointerId: 9, screenX: 100, screenY: 200,
    target: { closest: () => blocked }, preventDefault() {}
  });
  return { drag, calls, frames, fire, edge: () => edge };
}

test('locked overlay leaves pointer events alone even when a stale WebView receives them', async () => {
  const ui = editor(true, false);
  for (const type of ['mouse', 'touch', 'pen']) {
    ui.fire('pointerdown', type);
    ui.fire('pointermove', type);
    ui.fire('pointerup', type);
  }
  await ui.drag.settled();
  assert.equal(ui.frames.size, 0);
  assert.deepEqual(ui.calls, []);
});

test('mouse move flood never queues WebView updates', async () => {
  const ui = editor();
  ui.fire('pointerdown');
  await flush();
  for (let i = 0; i < 500; ++i) ui.fire('pointermove');
  assert.equal(ui.frames.size, 0);
  ui.fire('pointerup');
  ui.fire('lostpointercapture');
  await ui.drag.settled();
  assert.deepEqual(ui.calls, ['mouse','end']);
  assert.equal(ui.edge().top, 39);
});

test('quick cancel, blur and release settle exactly once, controls do not drag', async () => {
  const ui = editor();
  ui.fire('pointerdown', 'mouse', true);
  ui.fire('pointerup');
  ui.fire('pointerdown');
  ui.fire('pointercancel');
  ui.drag.finish();
  ui.fire('pointerup');
  await ui.drag.settled();
  assert.deepEqual(ui.calls, ['mouse','end']);
});

for (const type of ['touch', 'pen', 'mouse']) {
  test(type + ' fallback coalesces motion and finishes on release', async () => {
    const ui = editor(false);
    ui.fire('pointerdown',type);
    await flush();
    for (let i=0;i<80;++i) ui.fire('pointermove',type);
    assert.equal(ui.frames.size,1);
    ui.frames.values().next().value();
    await flush();
    ui.fire('pointerup',type);
    await ui.drag.settled();
    assert.deepEqual(ui.calls,[type==='mouse'?'mouse':'begin','update','end']);
  });
}
