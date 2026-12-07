// client.js: pointer positions, hover / move / drag, keys, focus, layers,
// overlays and the choice controls (#17, #18, #19, #25).
//
// Run: node --test crates/prism-web/tests/js/
import { test } from "node:test";
import assert from "node:assert/strict";
import { boot, cssOf, styleOf } from "./dom.mjs";

function live(patches) {
  const page = boot();
  page.ws.open();
  page.ws.deliver({ t: "reset", p: patches });
  return page;
}
const sent = (page) => page.ws.sent.filter((m) => m.t !== "lifecycle" && m.t !== "device");
const lastSent = (page) => sent(page).at(-1);
const flushFrames = (page) => page.frames.splice(0).forEach((f) => f());
/** A root view holding `kids` (create patches included by the caller). */
const root = (kids) => [{ op: "create", id: 1, kind: "view" }, { op: "children", id: 1, children: kids }, { op: "root", id: 1 }];
/** An element whose box is 200 × 100 at (50, 20). */
const placed = (el) => { el.getBoundingClientRect = () => ({ left: 50, top: 20, width: 200, height: 100, right: 250, bottom: 120 }); return el; };

test("clicks say where they landed; keyboard activations do not", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "clickable", id: 2, on: true },
    ...root([2]),
  ]);
  const el = placed(page.node(2));
  el.dispatchEvent({ type: "click", detail: 1, clientX: 80, clientY: 45 });
  assert.deepEqual(lastSent(page), { t: "click", id: 2, x: 30, y: 25 });
  el.dispatchEvent({ type: "click", detail: 0, clientX: 0, clientY: 0 });
  assert.deepEqual(lastSent(page), { t: "click", id: 2 });
});

test("middle, back and forward clicks are reported, without autoscroll (#215)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "pointer", id: 2, mask: 128 },
    ...root([2]),
  ]);
  const el = placed(page.node(2));
  const down = { type: "mousedown", button: 1 };
  el.dispatchEvent(down);
  assert.equal(down.defaultPrevented, true, "no autoscroll");
  const left = { type: "mousedown", button: 0 };
  el.dispatchEvent(left);
  assert.equal(!!left.defaultPrevented, false, "the primary button is untouched");
  el.dispatchEvent({ type: "auxclick", button: 1, detail: 1, clientX: 60, clientY: 30, ctrlKey: true });
  assert.deepEqual(lastSent(page), { t: "auxclick", id: 2, button: "middle", mods: 2, n: 1, x: 10, y: 10 });
  el.dispatchEvent({ type: "auxclick", button: 3, detail: 1, clientX: 20, clientY: 20 });
  assert.equal(lastSent(page).button, "other:3");
  const n = sent(page).length;
  el.dispatchEvent({ type: "auxclick", button: 2, detail: 1, clientX: 20, clientY: 20 });
  assert.equal(sent(page).length, n, "the secondary button is the context menu's");
  page.ws.deliver({ t: "patch", p: [{ op: "pointer", id: 2, mask: 0 }] });
  el.dispatchEvent({ type: "auxclick", button: 1, detail: 1, clientX: 20, clientY: 20 });
  assert.equal(sent(page).length, n, "no longer listening");
});

test("hover and moves are reported, moves once per frame", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "pointer", id: 2, mask: 3 },
    ...root([2]),
  ]);
  const el = placed(page.node(2));
  el.dispatchEvent({ type: "pointerenter", clientX: 50, clientY: 20, bubbles: false });
  assert.deepEqual(lastSent(page), { t: "pointer", id: 2, phase: "enter", x: 0, y: 0 });
  for (const x of [60, 70, 90]) el.dispatchEvent({ type: "pointermove", clientX: x, clientY: 30 });
  assert.equal(sent(page).filter((m) => m.phase === "move").length, 0, "throttled to the next frame");
  flushFrames(page);
  const moves = sent(page).filter((m) => m.phase === "move");
  assert.deepEqual(moves, [{ t: "pointer", id: 2, phase: "move", x: 40, y: 10 }]);
  el.dispatchEvent({ type: "pointerleave", clientX: 300, clientY: 30, bubbles: false });
  assert.equal(lastSent(page).phase, "leave");
});

test("a fast drag off a small handle still starts, and clicks inside stay clicks (#194)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "pointer", id: 2, mask: 4 },
    { op: "create", id: 3, kind: "view" }, { op: "clickable", id: 3, on: true },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  const handle = placed(page.node(2));
  const body = page.document.body;
  const p = (target, type, x, y) => target.dispatchEvent({ type, pointerId: 7, button: 0, clientX: x, clientY: y });
  p(handle, "pointerdown", 60, 30);
  // The first move past the slop is already off the handle.
  p(body, "pointermove", 140, 30);
  assert.deepEqual(lastSent(page), { t: "drag", id: 2, x: 10, y: 10, dx: 80, dy: 0, phase: "start" });
  p(body, "pointerup", 150, 30);
  assert.deepEqual(lastSent(page), { t: "drag", id: 2, phase: "end", x: 10, y: 10, dx: 90, dy: 0 });
  // Released: moves elsewhere no longer drag it.
  const n = sent(page).length;
  p(body, "pointermove", 200, 30);
  assert.equal(sent(page).length, n);
  // A press on a child that does not move: no capture, the child clicks.
  page.timers.splice(0).forEach((t) => t.fn());
  p(page.node(3), "pointerdown", 61, 31);
  p(page.node(3), "pointerup", 61, 31);
  page.node(3).dispatchEvent({ type: "click", detail: 1, clientX: 61, clientY: 31 });
  assert.equal(lastSent(page).t, "click");
  assert.equal(lastSent(page).id, 3);
});

test("drags start past the slop, move once per frame, and do not click", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "pointer", id: 2, mask: 4 }, { op: "clickable", id: 2, on: true },
    ...root([2]),
  ]);
  const el = placed(page.node(2));
  assert.match(el.className, /prism-draggable/);
  const p = (type, x, y) => el.dispatchEvent({ type, pointerId: 1, button: 0, clientX: x, clientY: y });
  p("pointerdown", 60, 30);
  p("pointermove", 62, 31);
  assert.equal(sent(page).filter((m) => m.t === "drag").length, 0, "within the slop");
  p("pointermove", 70, 30);
  assert.deepEqual(lastSent(page), { t: "drag", id: 2, x: 10, y: 10, dx: 10, dy: 0, phase: "start" });
  p("pointermove", 80, 30);
  p("pointermove", 90, 32);
  flushFrames(page);
  assert.deepEqual(lastSent(page), { t: "drag", id: 2, x: 10, y: 10, dx: 30, dy: 2, phase: "move" });
  p("pointerup", 95, 32);
  assert.deepEqual(lastSent(page), { t: "drag", id: 2, phase: "end", x: 10, y: 10, dx: 35, dy: 2 });
  const before = sent(page).length;
  el.dispatchEvent({ type: "click", detail: 1, clientX: 95, clientY: 32 });
  assert.equal(sent(page).length, before, "the drag's click is swallowed");
  // A plain tap still clicks once the drag is over.
  page.timers.splice(0).forEach((t) => t.fn());
  p("pointerdown", 60, 30);
  p("pointerup", 60, 30);
  el.dispatchEvent({ type: "click", detail: 1, clientX: 60, clientY: 30 });
  assert.equal(lastSent(page).t, "click");
});

test("a touch drag starts after a long press; a swipe before scrolls, a mouse drags at once (#243)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "pointer", id: 2, mask: 4 }, { op: "dragdelay", id: 2, ms: 400 },
    ...root([2]),
  ]);
  const el = placed(page.node(2));
  assert.equal(el.hasAttribute("data-prism-hold"), true, "swipes may pan around it");
  const drags = () => sent(page).filter((m) => m.t === "drag");
  const p = (type, x, y, pointerType = "touch") => el.dispatchEvent({ type, pointerId: 3, pointerType, button: 0, clientX: x, clientY: y });
  const hold = () => page.timers.splice(0).filter((t) => t.ms === 400).forEach((t) => t.fn());
  // A swipe before the hold: no drag, even once the delay passes.
  p("pointerdown", 60, 30);
  p("pointermove", 90, 30);
  hold();
  assert.equal(drags().length, 0, "a swipe scrolls");
  p("pointerup", 90, 30);
  // Held still (within the slop): it lifts, then follows the finger.
  p("pointerdown", 60, 30);
  p("pointermove", 62, 31);
  assert.equal(drags().length, 0, "not before the delay");
  hold();
  assert.deepEqual(drags().at(-1), { t: "drag", id: 2, x: 10, y: 10, dx: 2, dy: 1, phase: "start" });
  const move = { type: "touchmove", cancelable: true };
  el.dispatchEvent(move);
  assert.equal(move.defaultPrevented, true, "lifted: the page no longer scrolls");
  p("pointermove", 120, 40);
  flushFrames(page);
  assert.deepEqual(drags().at(-1), { t: "drag", id: 2, x: 10, y: 10, dx: 60, dy: 10, phase: "move" });
  p("pointerup", 120, 40);
  assert.equal(drags().at(-1).phase, "end");
  const after = { type: "touchmove", cancelable: true };
  el.dispatchEvent(after);
  assert.equal(after.defaultPrevented, false, "released: scrolling again");
  // A mouse drags on movement, as before.
  page.timers.splice(0).forEach((t) => t.fn());
  p("pointerdown", 60, 30, "mouse");
  p("pointermove", 70, 30, "mouse");
  assert.deepEqual(drags().at(-1), { t: "drag", id: 2, x: 10, y: 10, dx: 10, dy: 0, phase: "start" });
  p("pointerup", 70, 30, "mouse");
  // Without the delay, touches drag on movement again.
  page.ws.deliver({ t: "patch", p: [{ op: "dragdelay", id: 2, ms: 0 }] });
  assert.equal(el.hasAttribute("data-prism-hold"), false);
  page.timers.splice(0).forEach((t) => t.fn());
  p("pointerdown", 60, 30);
  p("pointermove", 75, 30);
  assert.deepEqual(drags().at(-1), { t: "drag", id: 2, x: 10, y: 10, dx: 15, dy: 0, phase: "start" });
});

test("the middle and secondary buttons drag where allowed, with their keys (#136)", () => {
  const page = live([
    // Middle-button panning; the primary button does not drag here.
    { op: "create", id: 2, kind: "view" }, { op: "pointer", id: 2, mask: 32 },
    { op: "create", id: 3, kind: "view" }, { op: "pointer", id: 3, mask: 64 },
    ...root([2, 3]),
  ]);
  const canvas = placed(page.node(2));
  // Not selectable, whatever button drags it (#142).
  assert.match(canvas.className, /prism-draggable/);
  assert.match(page.node(3).className, /prism-draggable/);
  const p = (el, type, button, x, y, more = {}) => {
    const e = { type, pointerId: 1, button, clientX: x, clientY: y, ...more };
    el.dispatchEvent(e);
    return e;
  };
  const drags = () => sent(page).filter((m) => m.t === "drag");
  p(canvas, "pointerdown", 0, 60, 30);
  p(canvas, "pointermove", 0, 80, 30);
  p(canvas, "pointerup", 0, 80, 30);
  assert.equal(drags().length, 0, "the primary button selects");
  assert.ok(p(canvas, "pointerdown", 1, 60, 30, { shiftKey: true }).defaultPrevented, "no autoscroll");
  assert.ok(p(canvas, "mousedown", 1, 60, 30).defaultPrevented);
  // The keys held now go with each report (#223).
  p(canvas, "pointermove", 1, 70, 30, { shiftKey: true });
  assert.deepEqual(lastSent(page), { t: "drag", id: 2, x: 10, y: 10, dx: 10, dy: 0, button: "middle", mods: 1, phase: "start" });
  p(canvas, "pointerup", 1, 75, 30, { shiftKey: true });
  assert.deepEqual(lastSent(page), { t: "drag", id: 2, phase: "end", x: 10, y: 10, dx: 15, dy: 0, button: "middle", mods: 1 });
  assert.ok(p(canvas, "auxclick", 1, 75, 30).defaultPrevented, "no new tab, no paste");
  // The secondary button: a drag, then no context menu; a plain press keeps it.
  const pad = placed(page.node(3));
  p(pad, "pointerdown", 2, 60, 30);
  p(pad, "pointermove", 2, 60, 50);
  p(pad, "pointerup", 2, 60, 50);
  assert.equal(lastSent(page).button, "secondary");
  assert.ok(p(pad, "contextmenu", 2, 60, 50).defaultPrevented);
  assert.equal(p(pad, "contextmenu", 2, 60, 50).defaultPrevented, false);
});

test("clicks say their keys and count; released keys are reported (#159)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "clickable", id: 2, on: true },
    { op: "create", id: 3, kind: "view" }, { op: "keys", id: 3, local: false, global: true },
    ...root([2, 3]),
  ]);
  const el = placed(page.node(2));
  el.dispatchEvent({ type: "click", detail: 2, clientX: 80, clientY: 45, metaKey: true });
  assert.deepEqual(lastSent(page), { t: "click", id: 2, x: 30, y: 25, mods: 8, n: 2 });
  el.dispatchEvent({ type: "click", detail: 1, clientX: 80, clientY: 45 });
  assert.deepEqual(lastSent(page), { t: "click", id: 2, x: 30, y: 25 }, "a plain click stays plain");
  // Hold Space: down, then up to the same listeners.
  page.document.body.dispatchEvent({ type: "keydown", key: " " });
  page.document.body.dispatchEvent({ type: "keyup", key: " " });
  assert.deepEqual(lastSent(page), { t: "keyup", id: 0, key: " ", mods: 0 });
  // A release whose press was not reported says nothing.
  const count = sent(page).length;
  page.document.body.dispatchEvent({ type: "keyup", key: "x" });
  assert.equal(sent(page).length, count);
  // Losing the window releases the keys still held.
  page.document.body.dispatchEvent({ type: "keydown", key: "Shift", shiftKey: true });
  page.window.dispatchEvent({ type: "blur" });
  assert.deepEqual(lastSent(page), { t: "keyup", id: 0, key: "Shift", mods: 0 });
});

test("the app menus' shortcuts are taken before the browser (#161)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "keys", id: 2, local: false, global: true },
    ...root([2]),
  ]);
  page.ws.deliver({ t: "shortcuts", list: [["cmd+z", 7], ["cmd+shift+z", 8]] });
  // Not an Apple platform here: `cmd` is Ctrl.
  const key = (init) => {
    const e = { type: "keydown", key: "z", defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...init };
    page.window.dispatchEvent(e);
    if (!e.prismShortcut) page.document.body.dispatchEvent(e);
    return e;
  };
  const undo = key({ ctrlKey: true });
  assert.equal(undo.defaultPrevented, true);
  assert.deepEqual(lastSent(page), { t: "menu", id: 7 }, "the item runs, the key is not reported");
  key({ key: "Z", ctrlKey: true, shiftKey: true });
  assert.deepEqual(lastSent(page), { t: "menu", id: 8 });
  // Other keys go on as keys.
  const plain = key({ key: "z" });
  assert.equal(plain.defaultPrevented, false);
  assert.equal(lastSent(page).t, "key");
});

test("an app menu's real id comes back exact from its shortcut (#170)", () => {
  const page = live(root([]));
  // As the server sends it (the first app menu item, `app_menu_shortcut_ids_are_exact_in_the_page`):
  // the page parses the text, so an id above 2^53 would be rounded here.
  const id = "4503599627370497";
  page.ws.deliverText(`{"t":"shortcuts","list":[["cmd+k",${id}]]}`);
  const e = { type: "keydown", key: "k", ctrlKey: true, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
  page.window.dispatchEvent(e);
  assert.equal(e.defaultPrevented, true);
  const out = page.ws.sentText.at(-1);
  assert.equal(out, `{"t":"menu","id":${id}}`, "the server finds the item's handler");
});

test("consumed keys are reported, then kept from the focused field (#181)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "keys", id: 2, local: true, global: false },
    { op: "consume", id: 2, keys: ["ArrowDown", "Enter"] },
    { op: "create", id: 3, kind: "text_input" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  const field = page.node(3);
  // The field's own handler (submitting on Enter) must not run.
  let fieldSaw = 0;
  field.addEventListener("keydown", () => fieldSaw++);
  const key = (k) => {
    const e = { type: "keydown", key: k };
    field.dispatchEvent(e);
    return e;
  };
  const down = key("ArrowDown");
  assert.equal(down.defaultPrevented, true, "the caret does not move");
  assert.equal(lastSent(page).key, "ArrowDown");
  assert.equal(lastSent(page).id, 2);
  assert.equal(sent(page).filter((m) => m.t === "key").length, 1, "reported once");
  key("Enter");
  assert.equal(fieldSaw, 0, "the field never sees them");
  // Other keys type as usual.
  const a = key("ArrowLeft");
  assert.equal(a.defaultPrevented, false);
  assert.equal(fieldSaw, 1);
  // The menu closed: the field gets its keys back.
  page.ws.deliver({ t: "patch", p: [{ op: "consume", id: 2, keys: [] }] });
  assert.equal(key("ArrowDown").defaultPrevented, false);
  assert.equal(fieldSaw, 2);
});

test("chords are taken only with their modifiers held (#294)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "keys", id: 2, local: true, global: false },
    { op: "consume", id: 2, keys: ["cmd+b", "cmd+shift+z", "alt+ArrowUp"] },
    { op: "create", id: 3, kind: "text_input" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  const field = page.node(3);
  let fieldSaw = 0;
  field.addEventListener("keydown", () => fieldSaw++);
  const key = (k, mods = {}) => {
    const e = { type: "keydown", key: k, ...mods };
    field.dispatchEvent(e);
    return e;
  };
  // Not an Apple platform here: cmd is Ctrl.
  const bold = key("b", { ctrlKey: true });
  assert.equal(bold.defaultPrevented, true, "the browser's own shortcut does not run");
  assert.equal(lastSent(page).key, "b");
  assert.equal(lastSent(page).id, 2);
  assert.equal(key("Z", { ctrlKey: true, shiftKey: true }).defaultPrevented, true, "whatever the case");
  assert.equal(key("ArrowUp", { altKey: true }).defaultPrevented, true);
  assert.equal(fieldSaw, 0);
  // Without the chord, or with more held, the field types.
  assert.equal(key("b").defaultPrevented, false);
  assert.equal(key("b", { metaKey: true }).defaultPrevented, false);
  assert.equal(key("B", { ctrlKey: true, shiftKey: true }).defaultPrevented, false);
  assert.equal(key("ArrowUp").defaultPrevented, false);
  assert.equal(fieldSaw, 4);
});

test("keys are taken from a field only at the caret edges declared (#211)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "keys", id: 2, local: true, global: false },
    { op: "consume", id: 2, keys: ["ArrowUp@first-line", "ArrowDown@last-line", "ArrowLeft@start", "ArrowRight@end"] },
    { op: "create", id: 3, kind: "text_area" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  const field = page.node(3);
  field.value = "one\ntwo";
  const key = (k, at, to = at) => {
    field.selectionStart = at;
    field.selectionEnd = to;
    const e = { type: "keydown", key: k };
    field.dispatchEvent(e);
    return e;
  };
  // The caret on the first line: ↑ is the app's, ↓ moves the caret.
  assert.equal(key("ArrowUp", 2).defaultPrevented, true);
  assert.equal(lastSent(page).edges, "f");
  assert.equal(key("ArrowDown", 2).defaultPrevented, false);
  // On the last line: the other way round.
  assert.equal(key("ArrowDown", 5).defaultPrevented, true);
  assert.equal(key("ArrowUp", 5).defaultPrevented, false);
  assert.equal(lastSent(page).edges, "l");
  // ← at the start, → at the end; not inside.
  assert.equal(key("ArrowLeft", 0).defaultPrevented, true);
  assert.equal(lastSent(page).edges, "sf");
  assert.equal(key("ArrowLeft", 1).defaultPrevented, false);
  assert.equal(key("ArrowRight", 7).defaultPrevented, true);
  assert.equal(lastSent(page).edges, "el");
  // Text selected: the key acts on the selection.
  assert.equal(key("ArrowUp", 0, 3).defaultPrevented, false);
  assert.equal(lastSent(page).edges, "");
});

test("keys reach the focused element, and global listeners skip typing", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "keys", id: 2, local: true, global: false },
    { op: "create", id: 3, kind: "view" },
    { op: "create", id: 4, kind: "text_input" },
    { op: "children", id: 2, children: [3] },
    ...root([2, 4]),
  ]);
  const pad = page.node(2), inner = page.node(3), field = page.node(4);
  assert.equal(pad.getAttribute("tabindex"), "0", "a view with key handlers can take the focus");
  const key = (target, k, extra = {}) => target.dispatchEvent({ type: "keydown", key: k, ...extra });
  key(inner, "ArrowUp", { shiftKey: true });
  assert.deepEqual(lastSent(page), { t: "key", id: 2, key: "ArrowUp", mods: 1, repeat: false });
  // Nothing listens anywhere else: nothing is sent.
  const n = sent(page).length;
  key(field, "Escape");
  assert.equal(sent(page).length, n);
  // A global listener: hears Escape in the field, not the letters typed there.
  page.ws.deliver({ t: "patch", p: [{ op: "create", id: 5, kind: "view" }, { op: "keys", id: 5, local: false, global: true }, { op: "children", id: 1, children: [2, 4, 5] }] });
  key(field, "a");
  assert.equal(sent(page).length, n);
  key(field, "Escape");
  // In a field, with its selection (#86) and where its caret is (#211):
  // an empty field's caret is at every edge.
  assert.deepEqual(lastSent(page), { t: "key", id: 0, key: "Escape", mods: 0, repeat: false, sel: [0, 0], edges: "sefl" });
  key(field, "s", { metaKey: true });
  assert.equal(lastSent(page).mods, 8);
  key(page.document.body, "x");
  assert.equal(lastSent(page).key, "x");
  // Destroyed: unsubscribed.
  page.ws.deliver({ t: "patch", p: [{ op: "children", id: 1, children: [2, 4] }, { op: "destroy", id: 5 }] });
  const m = sent(page).length;
  key(page.document.body, "y");
  assert.equal(sent(page).length, m);
});

test("the app can focus a node and scroll it into view", () => {
  const page = live([
    { op: "create", id: 2, kind: "text_input" }, { op: "create", id: 3, kind: "checkbox" },
    ...root([2, 3]),
  ]);
  let revealed = null;
  page.node(2).scrollIntoView = (o) => { revealed = o; };
  page.ws.deliver({ t: "patch", p: [{ op: "reveal", id: 2 }, { op: "focus", id: 2 }] });
  assert.equal(revealed.block, "nearest");
  assert.equal(page.document.activeElement, page.node(2));
  page.ws.deliver({ t: "patch", p: [{ op: "focus", id: 3 }] });
  assert.equal(page.document.activeElement, page.node(3).firstChild, "a checkbox focuses its box");
});

test("the app can dismiss the keyboard (#29)", () => {
  const page = live([{ op: "create", id: 2, kind: "text_input" }, ...root([2])]);
  page.ws.deliver({ t: "patch", p: [{ op: "focus", id: 2 }] });
  assert.equal(page.document.activeElement, page.node(2));
  page.ws.deliver({ t: "patch", p: [{ op: "blur" }] });
  assert.equal(page.document.activeElement, page.document.body);
  // Nothing focused: nothing to do.
  page.ws.deliver({ t: "patch", p: [{ op: "blur" }] });
  assert.equal(page.document.activeElement, page.document.body);
});

test("layers are mounted above everything", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "create", id: 3, kind: "text" }, { op: "text", id: 3, text: "Saved" },
    { op: "children", id: 2, children: [3] },
    ...root([]),
    { op: "layers", ids: [2] },
  ]);
  const host = page.document.getElementById("prism-layers");
  assert.ok(host, "the client creates the layer host if the page has none");
  assert.equal(host.firstChild, page.node(2));
  assert.equal(host.textContent, "Saved");
  page.ws.deliver({ t: "patch", p: [{ op: "layers", ids: [] }] });
  assert.equal(host.childNodes.length, 0);
});

test("the first paint's layers stay until the live tree replaces them (#93)", () => {
  const page = boot({ layers: `<div data-pid="7" data-kind="view"><div data-pid="8" data-kind="text">Signed in</div></div>` });
  const host = page.document.getElementById("prism-layers");
  assert.equal(host.textContent, "Signed in", "shown before the socket connects");
  page.ws.open();
  page.ws.deliver({ t: "reset", p: [
    { op: "create", id: 2, kind: "view" }, { op: "create", id: 3, kind: "text" }, { op: "text", id: 3, text: "Signed in" },
    { op: "children", id: 2, children: [3] },
    ...root([]),
    { op: "layers", ids: [2] },
  ] });
  assert.equal(page.document.getElementById("prism-layers"), host, "the page's host is reused");
  assert.equal(host.childNodes.length, 1);
  assert.equal(host.firstChild, page.node(2));
  // A live session without layers clears the first paint's.
  const empty = boot({ layers: `<div data-pid="7" data-kind="view">Old</div>` });
  empty.ws.open();
  empty.ws.deliver({ t: "reset", p: root([]) });
  assert.equal(empty.document.getElementById("prism-layers").childNodes.length, 0);
});

test("a dialog keeps the focus the app asked for, not its first control (#148)", () => {
  // `dialog(…).open(true)` with a button, then an autofocused field, all
  // created in one render: the dialog opens at the end of the batch.
  const page = live([...root([])]);
  page.ws.deliver({ t: "patch", p: [
    { op: "create", id: 2, kind: "overlay" }, { op: "config", id: 2, config: "dialog" },
    { op: "value", id: 2, value: 1 },
    { op: "create", id: 3, kind: "button" }, { op: "text", id: 3, text: "x" },
    { op: "create", id: 4, kind: "text_input" },
    { op: "children", id: 2, children: [3, 4] },
    { op: "focus", id: 4 },
    { op: "children", id: 1, children: [2] },
  ] });
  assert.equal(page.node(2).firstChild.hasAttribute("open"), true);
  const field = page.node(4);
  assert.equal(page.document.activeElement, field._input || field);
});

test("dialogs open, close on Escape (back) and stay open when fixed", () => {
  const page = live([
    { op: "create", id: 2, kind: "overlay" }, { op: "config", id: 2, config: "dialog" },
    { op: "value", id: 2, value: 0 },
    ...root([2]),
  ]);
  const ov = page.node(2);
  const box = ov.firstChild;
  assert.equal(box.localName, "dialog");
  assert.match(box.className, /prism-ov-dialog/);
  assert.equal(box.hasAttribute("open"), false);
  page.ws.deliver({ t: "patch", p: [
    { op: "value", id: 2, value: 1 },
    { op: "create", id: 3, kind: "text" }, { op: "text", id: 3, text: "Sure?" },
    { op: "children", id: 2, children: [3] },
  ] });
  assert.equal(box.hasAttribute("open"), true);
  assert.equal(box.textContent, "Sure?", "content goes in the dialog");
  // Escape: the browser closes it (`close`); the app hears back.
  box.dispatchEvent({ type: "cancel" });
  box.close();
  box.dispatchEvent({ type: "close" });
  assert.deepEqual(lastSent(page), { t: "back", id: 2, depth: 0, reason: "escape" });
  // The app closing it says nothing back.
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 2, value: 1 }] });
  const n = sent(page).length;
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 2, value: 0 }] });
  box.dispatchEvent({ type: "close" });
  assert.equal(sent(page).length, n);
  // Fixed: Escape is refused.
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 2, config: "dialog fixed" }, { op: "value", id: 2, value: 1 }] });
  const cancel = { type: "cancel" };
  box.dispatchEvent(cancel);
  assert.equal(cancel.defaultPrevented, true);
});

test("popovers sit under their anchor and report light dismissal", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" }, { op: "config", id: 3, config: "popover" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  placed(page.node(2));
  const ov = page.node(3);
  const box = ov.firstChild;
  box.getBoundingClientRect = () => ({ left: 0, top: 0, width: 100, height: 60, right: 100, bottom: 60 });
  assert.equal(box.getAttribute("popover"), "auto");
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  assert.equal(box.style.top, "126px", "6 px under the anchor");
  assert.equal(box.style.left, "50px");
  box.dispatchEvent({ type: "toggle", newState: "closed" });
  assert.deepEqual(lastSent(page), { t: "back", id: 3, depth: 0, reason: "outside" });
  // Closed right after Escape: the reason is Escape (#156).
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  page.document.dispatchEvent({ type: "keydown", key: "Escape" });
  box.dispatchEvent({ type: "toggle", newState: "closed" });
  assert.deepEqual(lastSent(page), { t: "back", id: 3, depth: 0, reason: "escape" });
});

test("popovers open on the side and alignment they ask for, flipping without room (#113)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" }, { op: "config", id: 3, config: "popover side=trailing" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  // The anchor: 200 × 100 at (50, 20); the popover: 100 × 60.
  placed(page.node(2));
  const box = page.node(3).firstChild;
  box.getBoundingClientRect = () => ({ left: 0, top: 0, width: 100, height: 60, right: 100, bottom: 60 });
  const at = (config) => {
    page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config }, { op: "value", id: 3, value: 1 }] });
    return [box.style.left, box.style.top, box.dataset.side];
  };
  // A submenu: beside the anchor, tops lined up.
  assert.deepEqual(at("popover side=trailing"), ["256px", "20px", "right"]);
  assert.deepEqual(at("popover side=trailing align=center"), ["256px", "40px", "right"]);
  assert.deepEqual(at("popover side=trailing align=end"), ["256px", "60px", "right"]);
  // Below, trailing edges lined up: it grows towards the start.
  assert.deepEqual(at("popover align=end"), ["150px", "126px", "bottom"]);
  assert.deepEqual(at("popover align=center"), ["100px", "126px", "bottom"]);
  // Above: the window has room there (20 px above the anchor is too little,
  // so it flips below).
  assert.deepEqual(at("popover side=top"), ["50px", "126px", "bottom"]);
  // Leading: no room left of the anchor (50 px), so it flips to the right.
  assert.deepEqual(at("popover side=leading"), ["256px", "20px", "right"]);
  // Still works with light_dismiss(false) / take_focus(false) (#70).
  assert.deepEqual(at("popover manual keepfocus side=trailing"), ["256px", "20px", "right"]);
  assert.equal(box.getAttribute("popover"), "manual");
  // Near the window's right edge (1280 wide): a trailing submenu flips to
  // the leading side.
  page.node(2).getBoundingClientRect = () => ({ left: 1000, top: 300, width: 200, height: 30, right: 1200, bottom: 330 });
  assert.deepEqual(at("popover side=trailing"), ["894px", "300px", "left"]);
  // Room above: on top, ending at the anchor's top with the gap.
  assert.deepEqual(at("popover side=top align=end"), ["1100px", "234px", "top"]);
  // Right to left: trailing is the left side, start the right edge.
  page.document.documentElement.dir = "rtl";
  assert.deepEqual(at("popover side=trailing"), ["894px", "300px", "left"]);
  assert.deepEqual(at("popover"), ["1100px", "336px", "bottom"]);
  assert.deepEqual(at("popover align=end"), ["1000px", "336px", "bottom"]);
  page.document.documentElement.dir = "";
});

test("a popover inside an open popover is placed against its own anchor (#113)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" }, { op: "config", id: 3, config: "popover" }, { op: "value", id: 3, value: 1 },
    { op: "create", id: 4, kind: "view" },
    { op: "create", id: 5, kind: "overlay" }, { op: "config", id: 5, config: "popover side=trailing" }, { op: "value", id: 5, value: 1 },
    { op: "children", id: 4, children: [5] },
    { op: "children", id: 3, children: [4] },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  placed(page.node(2));
  const outer = page.node(3).firstChild, inner = page.node(5).firstChild;
  outer.getBoundingClientRect = () => ({ left: 0, top: 0, width: 220, height: 200, right: 220, bottom: 200 });
  // The item in the menu, where the menu sits (under the anchor).
  page.node(4).getBoundingClientRect = () => ({ left: 54, top: 130, width: 212, height: 28, right: 266, bottom: 158 });
  inner.getBoundingClientRect = () => ({ left: 0, top: 0, width: 160, height: 120, right: 160, bottom: 120 });
  flushFrames(page);
  assert.equal(outer.matches(":popover-open"), true);
  assert.equal(inner.matches(":popover-open"), true, "both stay open");
  assert.deepEqual([outer.style.left, outer.style.top], ["50px", "126px"]);
  assert.deepEqual([inner.style.left, inner.style.top], ["272px", "130px"], "beside its item, tops lined up");
});

test("a dialog opens beside its anchor, undimmed, at its size (#79)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=trailing placed backdrop=clear size=320x0" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  placed(page.node(2));
  const box = page.node(3).firstChild;
  box.getBoundingClientRect = () => ({ left: 0, top: 0, width: 320, height: 400, right: 320, bottom: 400 });
  assert.equal(box.dataset.prismBackdrop, "clear", "no dim, no blur");
  assert.equal(box.dataset.prismW, "1");
  assert.equal(box.style.getPropertyValue("--prism-ov-w"), "320px");
  assert.equal(box.dataset.prismH, undefined, "the height fits the content");
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  assert.equal(box.hasAttribute("open"), true, "still a modal dialog");
  assert.equal(box.dataset.prismPlaced, "1");
  assert.equal(box.style.left, "258px", "8 px after the anchor");
  assert.equal(box.style.top, "20px", "aligned with its top");
  // Right to left: trailing is on the left, where there is no room (the
  // anchor starts at 50): the other side.
  page.document.documentElement.dir = "rtl";
  page.window.dispatchEvent({ type: "resize" });
  assert.equal(box.style.left, "258px");
  page.document.documentElement.dir = "";
  // A click outside it (on the clear backdrop) still closes it.
  box.dispatchEvent({ type: "click", target: box, clientX: 900, clientY: 700 });
  assert.deepEqual(lastSent(page), { t: "back", id: 3, depth: 0, reason: "outside" });
  // No room on either side (a phone): centered as usual.
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  page.window.innerWidth = 390;
  page.window.dispatchEvent({ type: "resize" });
  assert.equal(box.dataset.prismPlaced, undefined);
  assert.equal(box.style.left, "");
  // Without a placement it is a centered dialog again (a side alone does
  // not place a dialog: `placed` does).
  page.window.innerWidth = 1280;
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "dialog side=trailing backdrop=dim" }] });
  page.window.dispatchEvent({ type: "resize" });
  assert.equal(box.dataset.prismPlaced, undefined);
  assert.equal(box.dataset.prismBackdrop, "dim");
  assert.equal(box.dataset.prismW, undefined);
});

test("a bare dialog drops Prism's box and stays modal (#166)", async () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=trailing placed backdrop=clear bare" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  placed(page.node(2));
  const box = page.node(3).firstChild;
  box.getBoundingClientRect = () => ({ left: 0, top: 0, width: 320, height: 400, right: 320, bottom: 400 });
  assert.equal(box.dataset.prismBare, "1");
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  assert.equal(box.hasAttribute("open"), true, "still a modal dialog");
  assert.equal(box.dataset.prismPlaced, "1");
  box.dispatchEvent({ type: "click", target: box, clientX: 900, clientY: 700 });
  assert.deepEqual(lastSent(page), { t: "back", id: 3, depth: 0, reason: "outside" });
  // Prism's box back without `bare`; popovers and sheets are never bare.
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "dialog side=trailing placed" }] });
  assert.equal(box.dataset.prismBare, "");
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "sheet bare" }] });
  assert.equal(page.node(3).firstChild.dataset.prismBare, "");
  // The stylesheet takes the box away: background, border, corners, shadow, animation.
  const { readFile } = await import("node:fs/promises");
  const css = await readFile(new URL("../../src/prism.css", import.meta.url), "utf8");
  const rule = css.split("\n").find((l) => l.startsWith('dialog.prism-overlay-box[data-prism-bare="1"] {'));
  assert.ok(rule, "a rule for bare dialogs");
  for (const d of ["background: transparent", "border: 0", "border-radius: 0", "box-shadow: none", "animation: none"]) assert.ok(rule.includes(d), d);
  assert.ok(css.indexOf(rule) > css.indexOf('[data-prism-backdrop="clear"] {'), "after the clear backdrop's border and shadow");
});

test("a placed dialog re-places when nested content grows or shrinks (#350)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=leading align=start placed bare size=320x0" },
    { op: "create", id: 4, kind: "view" },
    { op: "children", id: 3, children: [4] },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  page.window.innerWidth = 1280;
  page.window.innerHeight = 900;
  const anchor = page.node(2);
  anchor.getBoundingClientRect = () => ({ left: 500, top: 700, width: 200, height: 40, right: 700, bottom: 740 });
  const box = page.node(3).firstChild;
  let boxH = 170;
  box.getBoundingClientRect = () => ({ left: 0, top: 0, width: 320, height: boxH, right: 320, bottom: boxH });
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(page);
  assert.equal(box.dataset.prismPlaced, "1");
  assert.equal(box.dataset.side, "left");
  assert.equal(box.style.left, "172px");
  assert.equal(box.style.top, "700px");

  const ro = page.window.resizeObservers.find((o) => o.targets.includes(box));
  assert.ok(ro, "the placed dialog's box is observed");
  assert.ok(ro.targets.includes(anchor), "its anchor is observed too");

  // Nested content grows inside child 4 (overlay's direct child does not change).
  page.ws.deliver({ t: "patch", p: [
    { op: "create", id: 5, kind: "view" },
    { op: "children", id: 4, children: [5] },
  ] });
  boxH = 570;
  ro.cb([{ target: box }]);
  flushFrames(page);
  assert.equal(box.style.left, "172px");
  assert.equal(box.style.top, "322px", "clamped inside the 900 px window (900 - 570 - 8)");

  // Nested content collapses back: the dialog returns beside its anchor's top.
  page.ws.deliver({ t: "patch", p: [{ op: "children", id: 4, children: [] }] });
  boxH = 170;
  ro.cb([{ target: box }]);
  flushFrames(page);
  assert.equal(box.style.top, "700px");
});

test("placed overlays flip, unplace, track anchor resizes and isolate siblings (#350)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "popover side=bottom align=start" },
    { op: "create", id: 4, kind: "overlay" },
    { op: "config", id: 4, config: "dialog side=trailing align=start placed" },
    { op: "children", id: 2, children: [3, 4] },
    ...root([2]),
  ]);
  page.window.innerWidth = 1000;
  page.window.innerHeight = 900;
  const anchor = page.node(2);
  let anchorW = 200;
  anchor.getBoundingClientRect = () => ({ left: 400, top: 500, width: anchorW, height: 40, right: 400 + anchorW, bottom: 540 });
  const pop = page.node(3).firstChild;
  let popH = 100;
  pop.getBoundingClientRect = () => ({ left: 0, top: 0, width: 120, height: popH, right: 120, bottom: popH });
  const dlg = page.node(4).firstChild;
  let dlgW = 300;
  dlg.getBoundingClientRect = () => ({ left: 0, top: 0, width: dlgW, height: 200, right: dlgW, bottom: 200 });

  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }, { op: "value", id: 4, value: 1 }] });
  flushFrames(page);
  assert.equal(pop.dataset.side, "bottom");
  assert.equal(pop.style.top, "546px");
  assert.equal(dlg.dataset.prismPlaced, "1");
  assert.equal(dlg.dataset.side, "right");
  assert.equal(dlg.style.left, "608px");

  const popRo = page.window.resizeObservers.find((o) => o.targets.includes(pop));
  const dlgRo = page.window.resizeObservers.find((o) => o.targets.includes(dlg));
  assert.ok(popRo && dlgRo && popRo !== dlgRo);

  // Popover grows too tall to fit below: flips above the anchor.
  popH = 400;
  popRo.cb([{ target: pop }]);
  flushFrames(page);
  assert.equal(pop.dataset.side, "top");
  assert.equal(pop.style.top, "94px");
  // Idle frame clears the resize chain, then shrinking flips back below.
  flushFrames(page);
  popH = 100;
  popRo.cb([{ target: pop }]);
  flushFrames(page);
  assert.equal(pop.dataset.side, "bottom");
  assert.equal(pop.style.top, "546px");

  // Placed dialog grows wider than either side has room for: unplaces (centers),
  // keeping its observer so shrinking back places it beside the anchor again.
  dlgW = 500;
  dlgRo.cb([{ target: dlg }]);
  flushFrames(page);
  assert.equal(dlg.dataset.prismPlaced, undefined);
  assert.equal(dlg.style.left, "");
  assert.equal(dlgRo.disconnected, false);
  flushFrames(page);
  dlgW = 300;
  dlgRo.cb([{ target: dlg }]);
  flushFrames(page);
  assert.equal(dlg.dataset.prismPlaced, "1");
  assert.equal(dlg.style.left, "608px");

  // Anchor resizes wider: closing the popover leaves the sibling dialog observing.
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 0 }] });
  assert.equal(popRo.disconnected, true);
  assert.equal(dlgRo.disconnected, false);
  anchorW = 260;
  dlgRo.cb([{ target: anchor }]);
  flushFrames(page);
  assert.equal(dlg.style.left, "668px", "follows the wider anchor");
});

test("placed overlay ResizeObserver disconnects on close, mode switch, replacement, destroy and reset (#350)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=trailing placed" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  placed(page.node(2));
  const ov = page.node(3);
  let box = ov.firstChild;
  let boxH = 150;
  const bindRect = (b) => { b.getBoundingClientRect = () => ({ left: 0, top: 0, width: 200, height: boxH, right: 200, bottom: boxH }); };
  bindRect(box);
  const observerOf = (b) => page.window.resizeObservers.findLast((o) => o.targets.includes(b));

  // 1. Close via patch.
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(page);
  const ro1 = observerOf(box);
  assert.ok(ro1);
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 0 }] });
  assert.equal(ro1.disconnected, true);
  assert.equal(ro1.targets.length, 0);
  // Stale callback after close does nothing and queues no frames.
  boxH = 400;
  ro1.cb([{ target: box }]);
  assert.equal(page.frames.length, 0);

  // 2. Dismiss via backdrop click.
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(page);
  const ro2 = observerOf(box);
  assert.ok(ro2 && ro2 !== ro1);
  box.dispatchEvent({ type: "click", target: box, clientX: 900, clientY: 700 });
  assert.equal(ro2.disconnected, true);

  // 3. Transition from placed dialog to centered (non-placed) dialog.
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(page);
  const ro3 = observerOf(box);
  assert.ok(ro3);
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "dialog side=trailing" }] });
  assert.equal(ro3.disconnected, true);
  assert.equal(box.dataset.prismPlaced, undefined);

  // 4. Re-enable placed, then replace box element (dialog -> popover -> sheet).
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "dialog side=trailing placed" }] });
  flushFrames(page);
  const ro4 = observerOf(box);
  assert.ok(ro4);
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "popover side=trailing" }] });
  assert.equal(ro4.disconnected, true, "old dialog observer disconnected on element replacement");
  box = ov.firstChild;
  bindRect(box);
  const ro5 = observerOf(box);
  assert.ok(ro5 && ro5 !== ro4, "new popover box is observed");
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "sheet" }] });
  assert.equal(ro5.disconnected, true, "disconnected when switching to sheet");

  // 5. Destroy disconnects active observer.
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "dialog side=trailing placed" }] });
  box = ov.firstChild;
  bindRect(box);
  flushFrames(page);
  const ro6 = observerOf(box);
  assert.ok(ro6);
  page.ws.deliver({ t: "patch", p: [{ op: "destroy", id: 3 }] });
  assert.equal(ro6.disconnected, true);

  // 6. Session reset disconnects all active observers.
  page.ws.deliver({ t: "reset", p: [
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=trailing placed" },
    { op: "value", id: 3, value: 1 },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ] });
  placed(page.node(2));
  const ro7 = observerOf(page.node(3).firstChild);
  assert.ok(ro7);
  page.ws.deliver({ t: "reset", p: [...root([])] });
  assert.equal(ro7.disconnected, true);
});

test("placed overlay ResizeObserver coalesces, skips unchanged sizes and breaks oscillation loops (#350)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=leading align=start placed size=320x0" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  page.window.innerWidth = 1280;
  page.window.innerHeight = 900;
  const anchor = page.node(2);
  anchor.getBoundingClientRect = () => ({ left: 500, top: 700, width: 200, height: 40, right: 700, bottom: 740 });
  const box = page.node(3).firstChild;
  let boxW = 320, boxH = 170;
  let reads = 0;
  box.getBoundingClientRect = () => {
    reads++;
    return { left: 0, top: 0, width: boxW, height: boxH, right: boxW, bottom: boxH };
  };
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(page);
  const ro = page.window.resizeObservers.find((o) => o.targets.includes(box));

  // Unchanged initial notification queues no frame.
  ro.cb([{ target: box }]);
  assert.equal(page.frames.length, 0);

  // Burst of notifications coalesces into one animation frame.
  boxH = 400;
  ro.cb([{ target: box }]);
  boxH = 570;
  ro.cb([{ target: box }]);
  ro.cb([{ target: box }]);
  assert.equal(page.frames.length, 1, "coalesced into one rAF");
  flushFrames(page);
  assert.equal(box.style.top, "322px");
  flushFrames(page); // idle frame clears chain

  // Ping-pong oscillation (each placement flips the box's own size A <-> B)
  // terminates cleanly without scheduling forever.
  let placements = 0;
  let lastTop = box.style.top;
  boxH = 200;
  ro.cb([{ target: box }]);
  for (let i = 0; i < 12 && page.frames.length; i++) {
    const hadPlace = box.style.top;
    flushFrames(page);
    if (box.style.top !== lastTop) {
      placements++;
      lastTop = box.style.top;
      // Simulate layout feedback: moving top flips boxH back to the other size.
      boxH = boxH === 200 ? 500 : 200;
      ro.cb([{ target: box }]);
    } else if (hadPlace === lastTop && page.frames.length === 0) {
      break;
    }
  }
  assert.ok(placements <= 2, `ping-pong loop terminated quickly (saw ${placements} placements)`);
  assert.equal(page.frames.length, 0, "no runaway frames left scheduled");
  // After settling, a later genuine resize still places the dialog.
  boxH = 600;
  ro.cb([{ target: box }]);
  assert.equal(page.frames.length, 1);
  flushFrames(page);
  assert.equal(box.style.top, "292px");

  // Synchronous re-entry from inside placement is ignored cleanly.
  const origRect = box.getBoundingClientRect;
  let reentered = false;
  box.getBoundingClientRect = () => {
    if (!reentered) {
      reentered = true;
      boxH = 450;
      ro.cb([{ target: box }]);
    }
    return origRect();
  };
  boxH = 420;
  ro.cb([{ target: box }]);
  flushFrames(page);
  assert.equal(reentered, true);
  assert.ok(reads > 0);
});

test("oscillation loop breaker holds under per-frame patches and inner popovers follow (#350)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=bottom align=start placed size=320x0" },
    { op: "create", id: 4, kind: "view" },
    { op: "create", id: 5, kind: "overlay" },
    { op: "config", id: 5, config: "popover side=bottom align=start" },
    { op: "children", id: 4, children: [5] },
    { op: "children", id: 3, children: [4] },
    { op: "create", id: 6, kind: "view" }, // unrelated node patched every frame
    { op: "children", id: 2, children: [3] },
    ...root([2, 6]),
  ]);
  page.window.innerWidth = 1280;
  page.window.innerHeight = 900;
  const anchor = page.node(2);
  anchor.getBoundingClientRect = () => ({ left: 400, top: 430, width: 200, height: 40, right: 600, bottom: 470 });
  const box = page.node(3).firstChild;
  // Feedback loop: 600 px tall when placed (cannot fit above or below -> centered),
  // 170 px tall when centered (fits below -> placed again).
  box.getBoundingClientRect = () => {
    const h = box.dataset.prismPlaced === "1" ? 600 : 170;
    return { left: 0, top: 0, width: 320, height: h, right: 320, bottom: h };
  };
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(page);
  const ro = page.window.resizeObservers.find((o) => o.targets.includes(box));
  assert.ok(ro);

  // Unrelated per-frame patch (e.g. a running animation elsewhere) must NOT reset the breaker.
  let flips = 0;
  let prevPlaced = box.dataset.prismPlaced;
  for (let frame = 0; frame < 30; frame++) {
    page.ws.deliver({ t: "patch", p: [{ op: "text", id: 6, text: `f${frame}` }] });
    ro.cb([{ target: box }]);
    flushFrames(page);
    if (box.dataset.prismPlaced !== prevPlaced) {
      flips++;
      prevPlaced = box.dataset.prismPlaced;
    }
  }
  assert.ok(flips >= 1 && flips <= 4, `unrelated per-frame patches must not defeat loop breaker (saw ${flips} flips)`);

  // Even a per-frame patch touching the dialog's own subtree is capped until an idle frame.
  const pageSub = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=bottom align=start placed size=320x0" },
    { op: "create", id: 4, kind: "view" },
    { op: "children", id: 3, children: [4] },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  pageSub.window.innerWidth = 1280;
  pageSub.window.innerHeight = 900;
  pageSub.node(2).getBoundingClientRect = () => ({ left: 400, top: 430, width: 200, height: 40, right: 600, bottom: 470 });
  const subBox = pageSub.node(3).firstChild;
  subBox.getBoundingClientRect = () => {
    const h = subBox.dataset.prismPlaced === "1" ? 600 : 170;
    return { left: 0, top: 0, width: 320, height: h, right: 320, bottom: h };
  };
  pageSub.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(pageSub);
  const subRo = pageSub.window.resizeObservers.find((o) => o.targets.includes(subBox));
  let subtreeFlips = 0;
  prevPlaced = subBox.dataset.prismPlaced;
  for (let frame = 0; frame < 20; frame++) {
    pageSub.ws.deliver({ t: "patch", p: [{ op: "text", id: 4, text: `s${frame}` }] });
    subRo.cb([{ target: subBox }]);
    flushFrames(pageSub);
    if (subBox.dataset.prismPlaced !== prevPlaced) {
      subtreeFlips++;
      prevPlaced = subBox.dataset.prismPlaced;
    }
  }
  assert.ok(subtreeFlips >= 2 && subtreeFlips <= 7, `hard cap must stop oscillation even under subtree patches (saw ${subtreeFlips} flips)`);

  // Caret-anchored popover: replaceAtCaret() on unrelated batches must not clear its loop breaker either.
  const pageCaret = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 4, kind: "text_input" }, { op: "text", id: 4, text: "abc" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "popover keepfocus side=bottom anchor=caret" },
    { op: "create", id: 6, kind: "view" },
    { op: "children", id: 2, children: [4, 3] },
    ...root([2, 6]),
  ]);
  pageCaret.window.innerWidth = 1280;
  pageCaret.window.innerHeight = 800;
  pageCaret.node(2).getBoundingClientRect = () => ({ left: 60, top: 500, width: 200, height: 40, right: 260, bottom: 540 });
  pageCaret.node(4).getBoundingClientRect = () => ({ left: 60, top: 500, width: 200, height: 40, right: 260, bottom: 540 });
  const caretBox = pageCaret.node(3).firstChild;
  let caretH = 100;
  caretBox.getBoundingClientRect = () => ({ left: 0, top: 0, width: 120, height: caretH, right: 120, bottom: caretH });
  pageCaret.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(pageCaret);
  const caretRo = pageCaret.window.resizeObservers.find((o) => o.targets.includes(caretBox));
  assert.ok(caretRo);
  // Start a resize-driven chain (100 -> 300 -> 200), then deliver an unrelated batch
  // that triggers replaceAtCaret(). The chain must survive so bouncing back to 300
  // is still recognized as a cycle instead of scheduling another frame.
  caretH = 300;
  caretRo.cb([{ target: caretBox }]);
  flushFrames(pageCaret); // records 300 in _placeChain, queues reset frame
  caretH = 200;
  caretRo.cb([{ target: caretBox }]); // schedules resize rAF (keeps reset frame from clearing)
  flushFrames(pageCaret); // records 200 in _placeChain, queues new reset frame
  pageCaret.ws.deliver({ t: "patch", p: [{ op: "text", id: 6, text: "tick" }] }); // runs replaceAtCaret()
  caretH = 300;
  const pendingBefore = pageCaret.frames.length;
  caretRo.cb([{ target: caretBox }]);
  assert.equal(pageCaret.frames.length, pendingBefore, "replaceAtCaret() on unrelated batch must not clear _placeChain");

  // Nested popover inside a placed dialog follows when the dialog grows and re-places.
  const page2 = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=leading align=start placed bare size=320x0" },
    { op: "create", id: 4, kind: "view" },
    { op: "create", id: 5, kind: "overlay" },
    { op: "config", id: 5, config: "popover side=bottom align=start" },
    { op: "children", id: 4, children: [5] },
    { op: "children", id: 3, children: [4] },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  page2.window.innerWidth = 1280;
  page2.window.innerHeight = 900;
  const anchor2 = page2.node(2);
  anchor2.getBoundingClientRect = () => ({ left: 500, top: 700, width: 200, height: 40, right: 700, bottom: 740 });
  const dlgBox = page2.node(3).firstChild;
  const innerAnchor = page2.node(4);
  const popBox = page2.node(5).firstChild;
  let dlgH = 170;
  dlgBox.getBoundingClientRect = () => ({ left: 0, top: 0, width: 320, height: dlgH, right: 320, bottom: dlgH });
  innerAnchor.getBoundingClientRect = () => {
    const dlgTop = parseFloat(dlgBox.style.top) || 0;
    return { left: 180, top: dlgTop + 20, width: 100, height: 24, right: 280, bottom: dlgTop + 44 };
  };
  popBox.getBoundingClientRect = () => ({ left: 0, top: 0, width: 120, height: 60, right: 120, bottom: 60 });
  page2.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }, { op: "value", id: 5, value: 1 }] });
  flushFrames(page2);
  assert.equal(dlgBox.style.top, "700px");
  assert.equal(popBox.style.top, "750px", "popover sits 6 px below inner anchor (700 + 44 + 6)");

  const dlgRo = page2.window.resizeObservers.find((o) => o.targets.includes(dlgBox));
  dlgH = 570;
  dlgRo.cb([{ target: dlgBox }]);
  flushFrames(page2);
  assert.equal(dlgBox.style.top, "322px");
  assert.equal(popBox.style.top, "372px", "inner popover moves with its dialog (322 + 44 + 6)");
});

test("placed overlays still work when ResizeObserver is unavailable (#350)", () => {
  const page = boot({ resizeObserver: false });
  page.ws.open();
  page.ws.deliver({ t: "reset", p: [
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" },
    { op: "config", id: 3, config: "dialog side=trailing align=start placed size=320x0" },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ] });
  placed(page.node(2));
  const box = page.node(3).firstChild;
  box.getBoundingClientRect = () => ({ left: 0, top: 0, width: 320, height: 200, right: 320, bottom: 200 });
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  flushFrames(page);
  assert.equal(box.dataset.prismPlaced, "1");
  assert.equal(box.style.left, "258px");
  assert.equal(box.style.top, "20px");
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 0 }] });
  page.ws.deliver({ t: "patch", p: [{ op: "destroy", id: 3 }] });
});

test("an overlay inserted already open is shown (#70)", () => {
  const page = live([...root([])]);
  // A menu that appears with its parent, open, in one patch.
  page.ws.deliver({ t: "patch", p: [
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" }, { op: "config", id: 3, config: "popover" }, { op: "value", id: 3, value: 1 },
    { op: "create", id: 4, kind: "text" }, { op: "text", id: 4, text: "/heading" },
    { op: "children", id: 3, children: [4] },
    { op: "children", id: 2, children: [3] },
    { op: "create", id: 5, kind: "overlay" }, { op: "config", id: 5, config: "dialog" }, { op: "value", id: 5, value: 1 },
    { op: "children", id: 1, children: [2, 5] },
  ] });
  const box = page.node(3).firstChild;
  assert.equal(box.isConnected, true);
  assert.equal(box.matches(":popover-open"), true, "the popover is shown");
  assert.equal(box.textContent, "/heading");
  const dialog = page.node(5).firstChild;
  assert.equal(dialog.hasAttribute("open"), true, "the dialog is shown (modal)");
  // Closing and reopening still works.
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 0 }] });
  assert.equal(box.matches(":popover-open"), false);
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  assert.equal(box.matches(":popover-open"), true);
});

test("an overlay open on the first render is shown", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "overlay" }, { op: "config", id: 3, config: "popover" }, { op: "value", id: 3, value: 1 },
    { op: "children", id: 2, children: [3] },
    ...root([2]),
  ]);
  assert.equal(page.node(3).firstChild.matches(":popover-open"), true);
});

test("a popover can leave the focus to its anchor's field (#70)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "text_input" },
    { op: "create", id: 4, kind: "overlay" }, { op: "config", id: 4, config: "popover manual keepfocus" },
    { op: "children", id: 2, children: [3, 4] },
    ...root([2]),
  ]);
  const field = page.node(3);
  field.focus();
  const box = page.node(4).firstChild;
  assert.equal(box.getAttribute("popover"), "manual", "no light dismiss");
  page.ws.deliver({ t: "patch", p: [
    { op: "value", id: 4, value: 1 },
    { op: "create", id: 5, kind: "view" }, { op: "clickable", id: 5, on: true }, { op: "text", id: 5, text: "Heading" },
    { op: "children", id: 4, children: [5] },
  ] });
  assert.equal(box.matches(":popover-open"), true);
  assert.equal(page.document.activeElement, field, "the field keeps the focus");
  // A press on an item does not take the focus; its click still runs.
  const item = page.node(5);
  const down = { type: "mousedown" };
  item.dispatchEvent(down);
  assert.equal(down.defaultPrevented, true);
  item.dispatchEvent({ type: "click", detail: 0 });
  assert.deepEqual(lastSent(page), { t: "click", id: 5 });
  // Escape inside a manual popover closes it (the app hears back).
  box.dispatchEvent({ type: "keydown", key: "Escape" });
  assert.deepEqual(lastSent(page), { t: "back", id: 4, depth: 0, reason: "escape" });
  // Leaving the focus: the browser's light dismiss stays off (#182 closes
  // it on presses around instead).
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 4, config: "popover keepfocus" }] });
  assert.equal(box.getAttribute("popover"), "manual");
  // Without `keepfocus` presses inside behave as usual.
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 4, config: "popover" }, { op: "value", id: 4, value: 1 }] });
  assert.equal(box.getAttribute("popover"), "auto");
  const plain = { type: "mousedown" };
  item.dispatchEvent(plain);
  assert.equal(plain.defaultPrevented, false);
});

test("a popover that leaves the focus closes on a press around it, which goes on (#182)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 3, kind: "text_input" },
    { op: "create", id: 4, kind: "overlay" }, { op: "config", id: 4, config: "popover keepfocus" },
    { op: "create", id: 5, kind: "view" }, { op: "text", id: 5, text: "Heading" },
    { op: "children", id: 4, children: [5] },
    { op: "children", id: 2, children: [3, 4] },
    ...root([2]),
  ]);
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 4, value: 1 }] });
  const box = page.node(4).firstChild;
  assert.equal(box.matches(":popover-open"), true);
  const press = (target) => {
    const e = { type: "pointerdown" };
    target.dispatchEvent(e);
    return e;
  };
  const backs = () => sent(page).filter((m) => m.t === "back").length;
  // Inside: it stays.
  press(page.node(5));
  assert.equal(backs(), 0);
  // On the anchor's field: it closes, and the press is not held.
  const onField = press(page.node(3));
  assert.deepEqual(lastSent(page), { t: "back", id: 4, depth: 0, reason: "outside" });
  assert.equal(onField.defaultPrevented, false, "the caret still moves");
  assert.equal(box.matches(":popover-open"), false);
  // `light_dismiss(false)` keeps it open.
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 4, config: "popover manual keepfocus" }, { op: "value", id: 4, value: 1 }] });
  press(page.node(3));
  assert.equal(backs(), 1);
  assert.equal(box.matches(":popover-open"), true);
});

test("checkboxes and radio groups are native inputs", () => {
  const page = live([
    { op: "create", id: 2, kind: "checkbox" }, { op: "text", id: 2, text: "Remember me" }, { op: "value", id: 2, value: 1 },
    { op: "create", id: 3, kind: "radio_group" }, { op: "config", id: 3, config: "row\nDaily\nWeekly" }, { op: "value", id: 3, value: 0 },
    { op: "a11y", id: 3, a11y: { role: "radiogroup", label: "Frequency", checked: null, disabled: false, hidden: false } },
    ...root([2, 3]),
  ]);
  const cb = page.node(2);
  assert.equal(cb.localName, "label");
  assert.equal(cb.firstChild.type, "checkbox");
  assert.equal(cb.firstChild.checked, true);
  assert.equal(cb.textContent, "Remember me");
  cb.firstChild.checked = false;
  cb.firstChild.dispatchEvent({ type: "change" });
  assert.deepEqual(lastSent(page), { t: "change", id: 2, v: 0 });
  const rg = page.node(3);
  assert.equal(rg.getAttribute("role"), "radiogroup");
  assert.equal(rg.getAttribute("aria-label"), "Frequency");
  assert.equal(rg.dataset.row, "1");
  const inputs = rg.querySelectorAll("input");
  assert.deepEqual(inputs.map((i) => [i.type, i.checked]), [["radio", true], ["radio", false]]);
  assert.equal(inputs[0].getAttribute("name"), inputs[1].getAttribute("name"));
  inputs[1].checked = true;
  inputs[1].dispatchEvent({ type: "change" });
  assert.deepEqual(lastSent(page), { t: "change", id: 3, v: 1 });
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  assert.deepEqual(inputs.map((i) => i.checked), [false, true]);
});

test("drawn radios: checked state, one tab stop per group, arrows move the choice (#84)", () => {
  const radio = (id, checked, extra = {}) =>
    ({ op: "a11y", id, a11y: { role: "radio", label: `Plan ${id}`, checked, disabled: false, hidden: false, ...extra } });
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "a11y", id: 2, a11y: { role: "radiogroup", label: "Plan", checked: null, disabled: false, hidden: false } },
    ...[3, 4, 5].flatMap((id) => [{ op: "create", id, kind: "view" }, { op: "clickable", id, on: true }]),
    radio(3, false), radio(4, false), radio(5, false, { disabled: true }),
    { op: "children", id: 2, children: [3, 4, 5] },
    ...root([2]),
  ]);
  const [a, b, c] = [3, 4, 5].map((id) => page.node(id));
  assert.equal(page.node(2).getAttribute("role"), "radiogroup");
  assert.equal(a.getAttribute("role"), "radio");
  assert.equal(a.getAttribute("aria-checked"), "false");
  // Nothing checked: the first operable radio is the group's tab stop.
  assert.deepEqual([a, b, c].map((r) => r.getAttribute("tabindex")), ["0", "-1", null]);
  page.ws.deliver({ t: "patch", p: [radio(4, true)] });
  assert.equal(b.getAttribute("aria-checked"), "true");
  assert.deepEqual([a, b].map((r) => r.getAttribute("tabindex")), ["-1", "0"]);
  // Arrows move the focus and check the radio they land on, skipping the
  // disabled one and wrapping around.
  b.focus();
  b.dispatchEvent({ type: "keydown", key: "ArrowDown" });
  assert.equal(page.document.activeElement, a);
  assert.deepEqual(lastSent(page), { t: "click", id: 3 });
  assert.deepEqual([a, b].map((r) => r.getAttribute("tabindex")), ["0", "-1"]);
  const left = { type: "keydown", key: "ArrowLeft" };
  a.dispatchEvent(left);
  assert.equal(left.defaultPrevented, true);
  assert.deepEqual(lastSent(page), { t: "click", id: 4 });
  // Right to left: the left arrow goes forward.
  page.document.documentElement.dir = "rtl";
  b.dispatchEvent({ type: "keydown", key: "ArrowLeft" });
  assert.deepEqual(lastSent(page), { t: "click", id: 3 });
  page.document.documentElement.dir = "";
  // Other keys and radios outside a group are left alone.
  const n = sent(page).length;
  a.dispatchEvent({ type: "keydown", key: "Tab" });
  page.ws.deliver({ t: "patch", p: [{ op: "create", id: 6, kind: "view" }, radio(6, false), ...root([2, 6]).slice(1, 2)] });
  page.node(6).dispatchEvent({ type: "keydown", key: "ArrowDown" });
  assert.equal(sent(page).length, n);
  assert.equal(page.node(6).getAttribute("tabindex"), "0");
});

test("text fields: max length, suggestions and a leading icon", () => {
  const page = live([
    { op: "create", id: 2, kind: "text_input" },
    { op: "style", id: 2, css: "color:red;" },
    { op: "config", id: 2, config: "max=24\nParis\nLyon" },
    { op: "icon", id: 2, icon: "magnifyingglass", glyph: "🔍" },
    ...root([2]),
  ]);
  const el = page.node(2);
  assert.equal(el.getAttribute("maxlength"), "24");
  const list = page.document.getElementById(el.getAttribute("list"));
  assert.equal(list.localName, "datalist");
  assert.deepEqual(list.children.map((o) => o.getAttribute("value")), ["Paris", "Lyon"]);
  assert.match(el.className, /prism-icon-field/);
  assert.match(el.style.cssText, /--prism-icon:url\("data:image\/svg\+xml,/);
  // A new style keeps the icon.
  page.ws.deliver({ t: "patch", p: [{ op: "style", id: 2, css: "color:blue;" }] });
  assert.match(cssOf(el), /color:blue;.*--prism-icon/);
  // Suggestions removed: no list.
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 2, config: "" }] });
  assert.equal(el.getAttribute("list"), null);
  assert.equal(el.getAttribute("maxlength"), null);
});

test("a time of day ignores the time zone", () => {
  const page = live([
    { op: "create", id: 2, kind: "date_picker" }, { op: "config", id: 2, config: "timeofday - -" },
    { op: "value", id: 2, value: 27000 },
    ...root([2]),
  ]);
  const el = page.node(2);
  assert.equal(el.type, "time");
  assert.equal(el.value, "07:30");
  el.value = "22:05";
  el.dispatchEvent({ type: "change" });
  assert.deepEqual(lastSent(page), { t: "change", id: 2, v: 22 * 3600 + 5 * 60 });
});

test("an optional date picker can be empty and cleared (#89)", () => {
  const page = live([
    { op: "create", id: 2, kind: "date_picker" }, { op: "config", id: 2, config: "date - - optional" },
    { op: "value", id: 2, value: null },
    { op: "create", id: 3, kind: "date_picker" }, { op: "config", id: 3, config: "date - -" },
    { op: "value", id: 3, value: 0 },
    ...root([2, 3]),
  ]);
  const el = page.node(2);
  assert.equal(el.type, "date");
  assert.equal(el.value, "");
  // Browsers offer to clear optional inputs only.
  assert.equal(el.required, false);
  assert.equal(page.node(3).required, true);
  // Picking a day fills it.
  el.value = "2026-11-18";
  el.dispatchEvent({ type: "change" });
  const picked = lastSent(page).v;
  assert.equal(new Date(picked * 1000).getDate(), 18);
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 2, value: picked }] });
  assert.equal(el.value, "2026-11-18");
  // The browser's clear (or every part erased) reports null.
  el.value = "";
  el.dispatchEvent({ type: "change" });
  assert.deepEqual(lastSent(page), { t: "change", id: 2, v: null });
  // The app's empty value does not write over parts being typed.
  let writes = 0;
  let typed = "";
  Object.defineProperty(el, "value", { get: () => typed, set: (v) => { writes += 1; typed = v; }, configurable: true });
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 2, value: null }] });
  assert.equal(writes, 0);
  // A picker that is not optional never reports an empty value.
  const count = sent(page).length;
  page.node(3).value = "";
  page.node(3).dispatchEvent({ type: "change" });
  assert.equal(sent(page).length, count);
});

test("a picker with a value has no empty option (#96)", () => {
  const page = live([
    { op: "create", id: 2, kind: "picker" }, { op: "config", id: 2, config: "English\nFrançais" },
    { op: "value", id: 2, value: 0 },
    { op: "create", id: 3, kind: "picker" }, { op: "config", id: 3, config: "Small\nLarge" },
    { op: "value", id: 3, value: -1 }, { op: "placeholder", id: 3, text: "Size" },
    ...root([2, 3]),
  ]);
  const texts = (el) => el.options.map((o) => o.textContent);
  const picked = page.node(2);
  assert.deepEqual(texts(picked), ["English", "Français"]);
  assert.equal(picked.selectedIndex, 0);
  picked.selectedIndex = 1;
  picked.dispatchEvent({ type: "change" });
  assert.deepEqual(lastSent(page), { t: "change", id: 2, v: 1 });
  // New options keep the choice, without an empty row.
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 2, config: "English\nFrançais\nDeutsch" }] });
  assert.deepEqual(texts(picked), ["English", "Français", "Deutsch"]);
  assert.equal(picked.selectedIndex, 1);
  // Nothing picked: the placeholder shows, until a choice is made.
  const empty = page.node(3);
  assert.deepEqual(texts(empty), ["Size", "Small", "Large"]);
  assert.equal(empty.selectedIndex, 0);
  empty.selectedIndex = 2;
  empty.dispatchEvent({ type: "change" });
  assert.deepEqual(lastSent(page), { t: "change", id: 3, v: 1 });
  assert.deepEqual(texts(empty), ["Small", "Large"]);
  assert.equal(empty.selectedIndex, 1);
  // Back to empty from the app.
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: -1 }] });
  assert.deepEqual(texts(empty), ["Size", "Small", "Large"]);
});

test("wheel and pinch go to the element, one report per frame (#133)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "pointer", id: 2, mask: 8 | 16 },
    { op: "create", id: 3, kind: "view" }, { op: "pointer", id: 3, mask: 8 },
    ...root([2, 3]),
  ]);
  const canvas = placed(page.node(2));
  const wheel = (el, init) => {
    const e = { type: "wheel", deltaX: 0, deltaY: 0, deltaMode: 0, clientX: 80, clientY: 45, ...init };
    el.dispatchEvent(e);
    return e;
  };
  // Two trackpad steps in one frame: one report, deltas added, scrolling taken.
  assert.ok(wheel(canvas, { deltaX: 3, deltaY: 10 }).defaultPrevented);
  wheel(canvas, { deltaY: 5, clientX: 90 });
  assert.equal(sent(page).filter((m) => m.t === "wheel").length, 0, "waits for the frame");
  flushFrames(page);
  assert.deepEqual(lastSent(page), { t: "wheel", id: 2, dx: 3, dy: 15, x: 40, y: 25, mods: 0, phase: "none", precise: true });
  // A mouse wheel in lines, with Shift: points, not precise.
  wheel(canvas, { deltaY: 3, deltaMode: 1, shiftKey: true });
  flushFrames(page);
  assert.deepEqual(lastSent(page), { t: "wheel", id: 2, dx: 0, dy: 48, x: 30, y: 25, mods: 1, phase: "none", precise: false });
  // A trackpad pinch (Ctrl + wheel): a scale, not a scroll.
  wheel(canvas, { deltaY: -10, ctrlKey: true });
  wheel(canvas, { deltaY: -10, ctrlKey: true });
  flushFrames(page);
  const pinch = lastSent(page);
  assert.equal(pinch.t, "magnify");
  assert.ok(Math.abs(pinch.scale - Math.exp(0.2)) < 1e-9, String(pinch.scale));
  // Safari's gesture events: the change since the last one.
  canvas.dispatchEvent({ type: "gesturestart", scale: 1, clientX: 80, clientY: 45 });
  assert.deepEqual(lastSent(page), { t: "magnify", id: 2, scale: 1, x: 30, y: 25, phase: "start" });
  canvas.dispatchEvent({ type: "gesturechange", scale: 2, clientX: 80, clientY: 45 });
  canvas.dispatchEvent({ type: "gestureend", scale: 3, clientX: 80, clientY: 45 });
  const [move, end] = sent(page).slice(-2);
  assert.deepEqual([move.phase, move.scale, end.phase, end.scale], ["move", 2, "end", 1.5]);
  // Wheel only: Ctrl + wheel is a wheel event with Ctrl held (the app zooms).
  const list = placed(page.node(3));
  assert.ok(wheel(list, { deltaY: -10, ctrlKey: true }).defaultPrevented);
  flushFrames(page);
  assert.deepEqual([lastSent(page).t, lastSent(page).id, lastSent(page).mods], ["wheel", 3, 2]);
  // Neither: the page scrolls.
  page.ws.deliver({ t: "patch", p: [{ op: "pointer", id: 3, mask: 0 }] });
  assert.equal(wheel(list, { deltaY: 10 }).defaultPrevented, false);
});

test("inert styles and hit testing", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "style", id: 2, css: "pointer-events:none;", inert: true },
    ...root([2]),
  ]);
  const el = page.node(2);
  assert.equal(el.hasAttribute("inert"), true);
  assert.equal(styleOf(el).pointerEvents, "none");
  page.ws.deliver({ t: "patch", p: [{ op: "style", id: 2, css: "" }] });
  assert.equal(el.hasAttribute("inert"), false);
});

test("tooltips: the browser's title, or the full text only while truncated (#216)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" }, { op: "create", id: 3, kind: "text" }, { op: "text", id: 3, text: "Quarterly report" },
    ...root([2, 3]),
  ]);
  const a11y = (id, extra) => page.ws.deliver({ t: "patch", p: [{ op: "a11y", id, a11y: { hidden: false, ...extra } }] });
  a11y(2, { tip: "Close tab" });
  assert.equal(page.node(2).getAttribute("title"), "Close tab");
  a11y(2, {});
  assert.equal(page.node(2).getAttribute("title"), null, "removed with the tooltip");
  const t = page.node(3);
  a11y(3, { tip: true });
  Object.assign(t, { scrollWidth: 100, clientWidth: 100, scrollHeight: 20, clientHeight: 20 });
  t.dispatchEvent({ type: "mouseenter", bubbles: false });
  assert.equal(t.getAttribute("title"), null, "fits: no tooltip");
  t.scrollWidth = 240;
  t.dispatchEvent({ type: "mouseenter", bubbles: false });
  assert.equal(t.getAttribute("title"), "Quarterly report");
});

test("a filled picture is cropped around its focal point (#218)", () => {
  const page = live([{ op: "create", id: 2, kind: "picture" }, ...root([2])]);
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 2, config: "object-position:20% 100%;" }] });
  assert.equal(page.node(2).style.objectPosition, "20% 100%");
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 2, config: "object-position:50% 50%;" }] });
  assert.equal(page.node(2).style.objectPosition, "50% 50%");
});

test("fields report when they take and lose the focus (#224)", () => {
  const page = live([{ op: "create", id: 2, kind: "text_input" }, { op: "create", id: 3, kind: "text_area" }, ...root([2, 3])]);
  page.node(2).dispatchEvent({ type: "focusin" });
  assert.deepEqual(lastSent(page), { t: "focus", id: 2, on: true });
  page.node(2).dispatchEvent({ type: "focusout" });
  assert.deepEqual(lastSent(page), { t: "focus", id: 2, on: false });
  page.node(3).dispatchEvent({ type: "focusin" });
  assert.deepEqual(lastSent(page), { t: "focus", id: 3, on: true });
});

test("a text area starts at its minimum rows (#235)", () => {
  const page = live([{ op: "create", id: 2, kind: "text_area" }, ...root([2])]);
  const t = page.node(2);
  assert.equal(t.rows, 3);
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 2, config: "rows=1" }] });
  assert.equal(t.rows, 1);
  assert.equal(t.style.getPropertyValue("--prism-rows"), "1");
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 2, config: "" }] });
  assert.equal(t.rows, 3);
  assert.equal(t.style.getPropertyValue("--prism-rows"), "");
});


test("a picked folder's files go up named by their path in it (#225)", async () => {
  const page = live([{ op: "create", id: 2, kind: "view" }, ...root([2])]);
  const inputs = [];
  const make = page.document.createElement.bind(page.document);
  page.document.createElement = (tag) => { const el = make(tag); if (tag === "input") inputs.push(el); return el; };
  page.ws.deliver({ t: "device", id: 7, call: "pick_folder" });
  assert.equal(inputs[0].webkitdirectory, true);
  const file = (path, text) => {
    const bytes = new TextEncoder().encode(text);
    return { name: path.split("/").pop(), webkitRelativePath: path, type: "text/markdown", size: bytes.length,
      slice: (a, b) => ({ arrayBuffer: async () => bytes.slice(a, b).buffer }) };
  };
  inputs[0].files = [file("Export/a.md", "a"), file("Export/notes/b.md", "b")];
  inputs[0].dispatchEvent({ type: "change" });
  for (let i = 0; i < 20; i++) await new Promise((r) => setImmediate(r));
  const start = page.ws.sent.find((m) => m.t === "upload_start" && m.id === 7);
  assert.deepEqual(start.files.map((f) => f.name), ["Export/a.md", "Export/notes/b.md"]);
  assert.deepEqual(page.ws.sent.filter((m) => m.id === 7).at(-1), { t: "device_reply", id: 7, uploaded: true });
});


test("drags report the keys held now, and their release makes no click (#223)", () => {
  const page = live([
    { op: "create", id: 1, kind: "view" }, { op: "clickable", id: 1, on: true },
    { op: "create", id: 2, kind: "view" }, { op: "pointer", id: 2, mask: 4 }, { op: "clickable", id: 2, on: true },
    { op: "children", id: 1, children: [2] },
    { op: "root", id: 1 },
  ]);
  const shape = placed(page.node(2));
  const p = (type, x, more = {}) => { const e = { type, pointerId: 1, button: 0, clientX: x, clientY: 30, ...more }; shape.dispatchEvent(e); return e; };
  const drags = () => sent(page).filter((m) => m.t === "drag");
  p("pointerdown", 60);
  p("pointermove", 80);
  assert.equal(drags().at(-1).mods, undefined);
  // ⇧ alone, mid-drag: the drag again, where it is, with ⇧.
  page.window.dispatchEvent({ type: "keydown", key: "Shift", shiftKey: true });
  flushFrames(page);
  assert.deepEqual(drags().at(-1), { t: "drag", id: 2, x: 10, y: 10, dx: 20, dy: 0, mods: 1, phase: "move" });
  p("pointermove", 90, { shiftKey: true, altKey: true });
  flushFrames(page);
  assert.equal(drags().at(-1).mods, 5);
  page.window.dispatchEvent({ type: "keyup", key: "Shift", altKey: true });
  flushFrames(page);
  assert.equal(drags().at(-1).mods, 4);
  p("pointerup", 90);
  assert.equal(drags().at(-1).phase, "end");
  // The click the release makes reaches no one, not even the parent.
  const before = sent(page).filter((m) => m.t === "click").length;
  const click = { type: "click", detail: 1, clientX: 90, clientY: 30 };
  shape.dispatchEvent(click);
  assert.equal(sent(page).filter((m) => m.t === "click").length, before);
  assert.ok(click.defaultPrevented);
  // The next press and click are clicks again.
  p("pointerdown", 60);
  p("pointerup", 60);
  shape.dispatchEvent({ type: "click", detail: 1, clientX: 60, clientY: 30 });
  assert.equal(sent(page).filter((m) => m.t === "click").length, before + 1);
});

test("keyboard bars show above the on-screen keyboard for the fields they serve (#242)", () => {
  // A row with a field that has its own bar (3 after 2), another field (4),
  // and the row's shared bar (5).
  const page = live([
    { op: "create", id: 2, kind: "text_input" },
    { op: "create", id: 3, kind: "overlay" }, { op: "config", id: 3, config: "keyboard field" }, { op: "value", id: 3, value: 1 },
    { op: "create", id: 4, kind: "text_input" },
    { op: "create", id: 5, kind: "overlay" }, { op: "config", id: 5, config: "keyboard" }, { op: "value", id: 5, value: 1 },
    { op: "create", id: 6, kind: "button" }, { op: "children", id: 3, children: [6] },
    { op: "create", id: 7, kind: "view" }, { op: "children", id: 5, children: [7] },
    ...root([2, 3, 4, 5]),
  ]);
  page.window.matchMedia = (q) => ({ matches: q === "(pointer: coarse)", addEventListener() {} });
  const own = page.node(3).firstChild, shared = page.node(5).firstChild;
  assert.ok(own.className.includes("prism-ov-keyboard"));
  assert.equal(own.getAttribute("popover"), "manual");
  assert.ok(own.contains(page.node(6)), "the bar's content is in its box");
  assert.ok(!own._popoverOpen && !shared._popoverOpen, "hidden until a field has the focus");
  own.getBoundingClientRect = () => ({ left: 0, top: 0, width: 1280, height: 44, right: 1280, bottom: 44 });
  Object.defineProperty(own, "offsetHeight", { value: 44 });
  // The field with its own bar: that one, on the viewport's bottom edge.
  page.node(2).focus();
  page.node(2).dispatchEvent({ type: "focusin" });
  assert.equal(own._popoverOpen, true);
  assert.ok(!shared._popoverOpen);
  assert.equal(own.style.top, "756px");
  assert.equal(own.style.width, "1280px");
  // A press on the bar keeps the focus in the field.
  const down = { type: "pointerdown", target: page.node(6) };
  page.node(6).dispatchEvent(down);
  assert.equal(down.defaultPrevented, true);
  // The other field: the row's shared bar.
  page.node(4).focus();
  page.node(4).dispatchEvent({ type: "focusin" });
  assert.ok(!own._popoverOpen);
  assert.equal(shared._popoverOpen, true);
  // No field focused: no bar.
  page.node(4).blur();
  page.node(4).dispatchEvent({ type: "focusout" });
  page.timers.splice(0).forEach((t) => t.fn());
  assert.ok(!own._popoverOpen && !shared._popoverOpen);
  // A desktop browser: never.
  page.window.matchMedia = () => ({ matches: false, addEventListener() {} });
  page.node(2).focus();
  page.node(2).dispatchEvent({ type: "focusin" });
  assert.ok(!own._popoverOpen);
});

test("a draggable carries its payload to the target under the pointer, previewed and scrolled (#251)", () => {
  const page = live([
    // A column (3, scrolling) holding a card (4), and another column (5).
    { op: "create", id: 3, kind: "scroll" }, { op: "dnd", id: 3, kind: null, preview: false, accepts: ["card"] },
    { op: "create", id: 4, kind: "view" }, { op: "pointer", id: 4, mask: 4 },
    { op: "dnd", id: 4, kind: "card", preview: true, accepts: [] },
    { op: "children", id: 3, children: [4] },
    { op: "create", id: 5, kind: "view" }, { op: "dnd", id: 5, kind: null, preview: false, accepts: ["card", "file"] },
    ...root([3, 5]),
  ]);
  const [column, card, other] = [page.node(3), page.node(4), page.node(5)];
  const box = (el, left, top, width, height) => { el.getBoundingClientRect = () => ({ left, top, width, height, right: left + width, bottom: top + height }); };
  box(column, 0, 0, 200, 300);
  Object.assign(column, { clientWidth: 200, clientHeight: 300, scrollHeight: 900, scrollTop: 40 });
  column.style.overflowY = "auto";
  box(card, 10, 50, 180, 60);
  box(other, 200, 0, 200, 300);
  // What the browser's hit-testing finds: the card, then the columns.
  page.document.elementFromPoint = (x, y) => (x >= 200 ? other : x >= 10 && x < 190 && y >= 50 && y < 110 ? card : column);
  const p = (type, x, y, extra = {}) => card.dispatchEvent({ type, pointerId: 1, button: 0, clientX: x, clientY: y, ...extra });
  p("pointerdown", 20, 60);
  p("pointermove", 20, 70);
  // Over itself: its column, the pointer in its content.
  assert.deepEqual(lastSent(page), { t: "drag", id: 4, x: 10, y: 10, dx: 0, dy: 10, over: 3, ox: 20, oy: 110, phase: "start" });
  const ghost = page.document.body.childNodes.find((n) => n.className && n.className.includes("prism-drag-preview"));
  assert.ok(ghost, "a copy follows the pointer");
  assert.equal(ghost.getAttribute("aria-hidden"), "true");
  assert.equal(ghost.style.pointerEvents, "none");
  assert.equal(column.hasAttribute("data-prism-drop"), true, "drop_hover");
  // Near the column's bottom edge: it scrolls every frame and the drag
  // goes again with the content that moved under the pointer.
  p("pointermove", 20, 290);
  flushFrames(page);
  assert.ok(column.scrollTop > 40, `scrolled to ${column.scrollTop}`);
  flushFrames(page);
  assert.equal(lastSent(page).over, 3);
  assert.ok(lastSent(page).oy > 330);
  // Into the other column, released there with ⌥.
  p("pointermove", 260, 100);
  flushFrames(page);
  assert.equal(column.hasAttribute("data-prism-drop"), false);
  assert.equal(other.hasAttribute("data-prism-drop"), true);
  p("pointerup", 262, 104, { altKey: true });
  assert.deepEqual(lastSent(page), { t: "drag", id: 4, phase: "end", x: 10, y: 10, dx: 242, dy: 44, mods: 4, over: 5, ox: 62, oy: 104 });
  assert.equal(other.hasAttribute("data-prism-drop"), false);
  assert.ok(!page.document.body.childNodes.includes(ghost), "the copy is gone");
  // A cancelled drag goes nowhere.
  page.timers.splice(0).forEach((t) => t.fn());
  p("pointerdown", 20, 60);
  p("pointermove", 260, 60);
  p("pointercancel", 260, 60);
  assert.equal(lastSent(page).phase, "cancel");
  assert.equal(lastSent(page).over, undefined);
});

test("a popover at a field's caret follows it as the user types and moves it (#328)", () => {
  const RS = "\u001e";
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 4, kind: "rich_input" }, { op: "rich", id: 4, runs: ["Hello {{na", ""].join(RS) },
    { op: "create", id: 3, kind: "overlay" }, { op: "config", id: 3, config: "popover keepfocus anchor=caret" },
    { op: "create", id: 5, kind: "text_input" },
    { op: "children", id: 3, children: [5] },
    { op: "children", id: 2, children: [4, 3] },
    ...root([2]),
  ]);
  placed(page.node(2));
  const field = page.node(4);
  field.getBoundingClientRect = () => ({ left: 60, top: 30, width: 180, height: 40, right: 240, bottom: 70 });
  const box = page.node(3).firstChild;
  box.getBoundingClientRect = () => ({ left: 0, top: 0, width: 100, height: 60, right: 100, bottom: 60 });
  const at = () => [box.style.left, box.style.top, box.dataset.side];
  // Not focused: no caret, so the whole field is the anchor (not the
  // parent, nor the popover's own field).
  page.ws.deliver({ t: "patch", p: [{ op: "value", id: 3, value: 1 }] });
  assert.deepEqual(at(), ["60px", "76px", "bottom"]);
  // Focused, the caret after "na": 6 px under its box, lined up with it.
  field.focus();
  const sel = page.document.getSelection();
  const text = field.firstChild.firstChild;
  sel.collapse(text, 10);
  sel.rect = { left: 130, top: 40, width: 0, height: 18, right: 130, bottom: 58 };
  page.document.dispatchEvent({ type: "selectionchange" });
  assert.deepEqual(at(), ["130px", "64px", "bottom"]);
  // Typing moves the caret: placed again in the same frame, no round trip.
  sel.rect = { left: 138, top: 40, width: 0, height: 18, right: 138, bottom: 58 };
  field.dispatchEvent({ type: "beforeinput", inputType: "insertText", data: "m" });
  assert.deepEqual(at(), ["138px", "64px", "bottom"], "placed while typing");
  assert.equal(page.document.activeElement, field, "the field keeps the focus");
  assert.equal(box.matches(":popover-open"), true, "typing does not close it");
  // A caret scrolled out of the field stays on its edge.
  sel.rect = { left: 400, top: 40, width: 0, height: 18, right: 400, bottom: 58 };
  page.document.dispatchEvent({ type: "selectionchange" });
  assert.deepEqual(at(), ["239px", "64px", "bottom"], "on the field's edge");
  // Near the window's bottom edge (800 high): it flips above the caret.
  field.getBoundingClientRect = () => ({ left: 60, top: 740, width: 180, height: 40, right: 240, bottom: 780 });
  sel.rect = { left: 130, top: 750, width: 0, height: 18, right: 130, bottom: 768 };
  page.ws.deliver({ t: "patch", p: [] });
  assert.deepEqual(at(), ["130px", "684px", "top"], "the field moved: placed again after the batch");
  // Its side and alignment as usual.
  page.ws.deliver({ t: "patch", p: [{ op: "config", id: 3, config: "popover keepfocus side=trailing anchor=caret" }] });
  assert.deepEqual(at(), ["137px", "732px", "right"], "beside the caret, kept inside the window");
});

test("a popover at the caret of a text input measures the input's caret (#328)", () => {
  const page = live([
    { op: "create", id: 2, kind: "view" },
    { op: "create", id: 4, kind: "text_input" }, { op: "text", id: 4, text: "abc" },
    { op: "create", id: 3, kind: "overlay" }, { op: "config", id: 3, config: "popover keepfocus anchor=caret" }, { op: "value", id: 3, value: 1 },
    { op: "children", id: 2, children: [4, 3] },
    ...root([2]),
  ]);
  placed(page.node(2));
  const field = page.node(4);
  field.getBoundingClientRect = () => ({ left: 60, top: 30, width: 180, height: 40, right: 240, bottom: 70 });
  const box = page.node(3).firstChild;
  box.getBoundingClientRect = () => ({ left: 0, top: 0, width: 100, height: 60, right: 100, bottom: 60 });
  // The hidden copy measures the caret: where it lands in the field.
  const make = page.document.createElement.bind(page.document);
  page.document.createElement = (tag) => {
    const el = make(tag);
    if (tag === "span" && !page.document._marked) {
      page.document._marked = true;
      el.getBoundingClientRect = () => ({ left: 25, top: 10, width: 0, height: 20, right: 25, bottom: 30 });
    }
    return el;
  };
  field.focus();
  field.setSelectionRange(2, 2);
  page.document._marked = false;
  field.dispatchEvent({ type: "keyup" });
  page.document.createElement = make;
  assert.equal(box.style.left, "85px", "the field's left + the caret's offset");
  assert.equal(box.style.top, "66px", "6 px under the caret's line");
});
