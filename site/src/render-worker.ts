/**
 * Dedicated Web Worker hosting DeskPaw's WebGL2/WebGPU WASM engine on an OffscreenCanvas,
 * plus an isolated one-shot `compile_extras` mode used by a second tiny worker to pre-compile
 * `cat_extras.wgsl` off both the main thread AND the active render loop.
 */

import initWasm, { DeskPawEngine, catalog_json, precompile_extras_offscreen } from './pkg/deskpaw_web.js';

interface InitMessage {
  type: 'init';
  canvas: OffscreenCanvas;
  wasmBytes: ArrayBuffer;
  cssW: number;
  cssH: number;
  dpr: number;
  reducedMotion: boolean;
  cursorEnabled: boolean;
  initialPointer: { x: number; y: number } | null;
}

interface CompileExtrasMessage {
  type: 'compile_extras';
  canvas: OffscreenCanvas;
  wasmBytes: ArrayBuffer;
}

interface ResizeMessage {
  type: 'resize';
  cssW: number;
  cssH: number;
  dpr: number;
}

interface LayoutMessage {
  type: 'layout';
  stageVisible: boolean;
  stageCx: number;
  stageFeetY: number;
  stageScale: number;
  stageClipTop: number;
  pgVisible: boolean;
  pgLeft: number;
  pgTop: number;
  pgWidth: number;
  pgHeight: number;
  pgScale: number;
  pgOwnsCursor: boolean;
  stageWalkActive: boolean;
  stageWalkPhase: number;
  stagePatrol: boolean;
  cursorFootprints: boolean;
}

interface ShowcaseMessage {
  type: 'showcase';
  characterId: string;
  idleMoveId: string;
  transitionYaw: number;
  transitionHop: number;
  baseHeading: number;
  outfitJson: string;
  coatJson: string;
}

type WorkerInMessage =
  | InitMessage
  | CompileExtrasMessage
  | ResizeMessage
  | LayoutMessage
  | ShowcaseMessage
  | { type: 'pointer_move'; x: number; y: number; overText: boolean }
  | { type: 'pointer_button'; button: number; down: boolean }
  | { type: 'wheel'; deltaY: number }
  | { type: 'touch_tap'; x: number; y: number }
  | { type: 'pg_pointer'; x: number; y: number; leftDown: boolean; justPressed: boolean }
  | { type: 'set_cursor_enabled'; enabled: boolean }
  | { type: 'set_reduced_motion'; reduced: boolean }
  | { type: 'set_paused'; paused: boolean }
  | { type: 'trigger_stage_hop' }
  | { type: 'commit_extras'; precompileMs: number }
  | { type: 'pg_action'; action: string; args?: unknown[] };

const SCALE_STEPS = [1.0, 0.85, 0.72, 0.6];

let canvas: OffscreenCanvas | null = null;
let engine: DeskPawEngine | null = null;
let cssW = 1280;
let cssH = 800;
let baseDpr = 1;
let scaleIdx = 0;
let emaIntervalMs = 16.67;
let slowFrames = 0;
let fastFrames = 0;
let lastScaleChangeMs = 0;

let paused = false;
let stageVisible = true;
let pgVisible = false;
let cursorEnabled = true;
let pgLeft = 0;
let pgTop = 0;
let pgWidth = 400;
let pgHeight = 360;

let rafHandle: number | null = null;
let lastRafMs = 0;
let firstFrameSent = false;
let extrasRequestedSent = false;
let extrasPrecompileMs: number | null = null;
let extrasCommitMs: number | null = null;
let clearedWhileIdle = false;
let lastPgFxActive = false;
let lastDebugSentMs = 0;
const frameTimes: number[] = [];

const scheduleFrame = (cb: (now: number) => void): number => {
  if (typeof self.requestAnimationFrame === 'function') {
    return self.requestAnimationFrame(cb);
  }
  return self.setTimeout(() => cb(performance.now()), 16);
};

const cancelFrame = (id: number): void => {
  if (typeof self.cancelAnimationFrame === 'function') {
    self.cancelAnimationFrame(id);
  } else {
    self.clearTimeout(id);
  }
};

function currentResScale(): number {
  return SCALE_STEPS[scaleIdx] ?? 1.0;
}

function applyCanvasSize(): void {
  if (!canvas || !engine) return;
  const effectiveDpr = Math.min(2.0, Math.max(0.55, baseDpr * currentResScale()));
  const pw = Math.max(1, Math.round(cssW * effectiveDpr));
  const ph = Math.max(1, Math.round(cssH * effectiveDpr));
  if (canvas.width !== pw || canvas.height !== ph) {
    canvas.width = pw;
    canvas.height = ph;
  }
  engine.resize(cssW, cssH, effectiveDpr);
}

function updateDynamicScale(intervalMs: number, now: number): void {
  // Ignore multi-second resume gaps (tab switch / idle wake), smooth double-buffered frame jitter with EMA.
  if (intervalMs <= 0 || intervalMs > 2500) return;
  emaIntervalMs = emaIntervalMs * 0.82 + intervalMs * 0.18;
  if (emaIntervalMs > 36) {
    slowFrames += 1;
    fastFrames = 0;
    if (slowFrames >= 8 && scaleIdx < SCALE_STEPS.length - 1 && now - lastScaleChangeMs >= 1600) {
      scaleIdx += 1;
      slowFrames = 0;
      lastScaleChangeMs = now;
      applyCanvasSize();
      postDebug(true);
    }
  } else if (emaIntervalMs < 20) {
    fastFrames += 1;
    slowFrames = 0;
    if (fastFrames >= 50 && scaleIdx > 0 && now - lastScaleChangeMs >= 4000) {
      scaleIdx -= 1;
      fastFrames = 0;
      lastScaleChangeMs = now;
      applyCanvasSize();
      postDebug(true);
    }
  } else {
    slowFrames = Math.max(0, slowFrames - 1);
    fastFrames = Math.max(0, fastFrames - 1);
  }
}

function checkExtrasNeed(): void {
  if (!engine || extrasRequestedSent) return;
  if (engine.needs_extras_compile()) {
    extrasRequestedSent = true;
    // Defer off the current message/draw turn so safe holdback frame paints first, then compile once in Worker.
    self.setTimeout(() => {
      if (!engine || engine.extras_pipeline_created()) return;
      const commitMs = engine.compile_extras_now();
      extrasPrecompileMs = 0;
      extrasCommitMs = Number(commitMs.toFixed(1));
      self.postMessage({
        type: 'extras_ready',
        precompileMs: 0,
        commitMs: extrasCommitMs,
        extrasCompileMs: extrasCommitMs,
        debugJson: engine.debug_state_json(),
      });
    }, 32);
  }
}

function anyPetActive(): boolean {
  return stageVisible || pgVisible || cursorEnabled;
}

function ensureLoopRunning(): void {
  if (!engine || paused) return;
  if (!anyPetActive()) {
    if (!clearedWhileIdle) {
      engine.clear_canvas();
      clearedWhileIdle = true;
    }
    return;
  }
  clearedWhileIdle = false;
  if (rafHandle === null) {
    lastRafMs = performance.now();
    rafHandle = scheduleFrame(tick);
  }
}

function stopLoop(): void {
  if (rafHandle !== null) {
    cancelFrame(rafHandle);
    rafHandle = null;
  }
}

function postDebug(force = false): void {
  if (!engine) return;
  const now = performance.now();
  if (!force && now - lastDebugSentMs < 140) return;
  lastDebugSentMs = now;
  const sorted = [...frameTimes].sort((a, b) => a - b);
  const avg = sorted.length ? sorted.reduce((a, b) => a + b, 0) / sorted.length : 0;
  const p95 = sorted.length ? sorted[Math.floor(sorted.length * 0.95)] : 0;
  self.postMessage({
    type: 'debug',
    debugJson: engine.debug_state_json(),
    extrasReady: engine.extras_pipeline_created(),
    extrasPrecompileMs,
    extrasCommitMs,
    avgFrameMs: Number(avg.toFixed(2)),
    p95FrameMs: Number(p95.toFixed(2)),
    frameCount: frameTimes.length,
    resScale: currentResScale(),
  });
}

function tick(_rafTs: number): void {
  rafHandle = null;
  if (!engine || paused) return;
  if (!anyPetActive()) {
    if (!clearedWhileIdle) {
      engine.clear_canvas();
      clearedWhileIdle = true;
    }
    return;
  }

  // Always use performance.now() on both sides so Worker rAF timestamp origin never skews intervalMs.
  const now = performance.now();
  const intervalMs = lastRafMs > 0 ? now - lastRafMs : 16.67;
  lastRafMs = now;
  const dt = Math.min(0.05, Math.max(0.001, intervalMs / 1000));

  const t0 = performance.now();
  let ok = false;
  try {
    ok = engine.frame(dt);
  } catch (err) {
    self.postMessage({ type: 'error', error: String(err) });
    return;
  }
  const dur = performance.now() - t0;
  frameTimes.push(dur);
  if (frameTimes.length > 240) frameTimes.shift();

  if (ok && !firstFrameSent) {
    firstFrameSent = true;
    self.postMessage({
      type: 'first_frame',
      debugJson: engine.debug_state_json(),
      resScale: currentResScale(),
    });
  } else {
    updateDynamicScale(intervalMs, now);
  }

  // Forward footprints & playground ball/food ONLY when active (avoid per-frame empty messages)
  const rawPrints = engine.take_footprints_json();
  const hasPrints = rawPrints !== '[]';
  let pgFx: Record<string, unknown> | null = null;
  if (pgVisible) {
    const livePg = JSON.parse(engine.playground_state_json());
    const fxNow = Boolean(livePg.ball?.present || livePg.food?.present);
    if (fxNow || lastPgFxActive) {
      lastPgFxActive = fxNow;
      pgFx = {
        visible: true,
        left: pgLeft,
        top: pgTop,
        width: pgWidth,
        height: pgHeight,
        ball: livePg.ball,
        food: livePg.food,
      };
    }
  } else if (lastPgFxActive) {
    lastPgFxActive = false;
    pgFx = null;
  }

  if (hasPrints || pgFx !== null) {
    self.postMessage({
      type: 'tick_fx',
      printsJson: hasPrints ? rawPrints : null,
      pgFx,
    });
  }

  postDebug(false);
  rafHandle = scheduleFrame(tick);
}

self.onmessage = async (ev: MessageEvent<WorkerInMessage>) => {
  const msg = ev.data;
  try {
    if (msg.type === 'compile_extras') {
      await initWasm({ module_or_path: msg.wasmBytes });
      const compileMs = await precompile_extras_offscreen(msg.canvas);
      self.postMessage({ type: 'extras_precompiled', compileMs: Number(compileMs.toFixed(1)) });
      return;
    }

    if (msg.type === 'init') {
      canvas = msg.canvas;
      cssW = Math.max(1, msg.cssW);
      cssH = Math.max(1, msg.cssH);
      baseDpr = Math.min(2.0, Math.max(1, msg.dpr || 1));
      reducedMotionInit(msg);
      await initWasm({ module_or_path: msg.wasmBytes });
      engine = await DeskPawEngine.create_offscreen(canvas);
      applyCanvasSize();
      engine.set_reduced_motion(msg.reducedMotion);
      engine.set_cursor_enabled(msg.cursorEnabled);
      if (msg.initialPointer) {
        engine.pointer_move(msg.initialPointer.x, msg.initialPointer.y, false);
      }
      self.postMessage({
        type: 'ready',
        backend: engine.backend_info(),
        shaderCompileMs: Math.round(engine.shader_compile_ms()),
        catalogJson: catalog_json(),
        pgStateJson: engine.playground_state_json(),
        debugJson: engine.debug_state_json(),
        resScale: currentResScale(),
      });
      ensureLoopRunning();
      return;
    }

    if (!engine) return;

    switch (msg.type) {
      case 'resize':
        cssW = Math.max(1, msg.cssW);
        cssH = Math.max(1, msg.cssH);
        baseDpr = Math.min(2.0, Math.max(1, msg.dpr || 1));
        applyCanvasSize();
        ensureLoopRunning();
        break;

      case 'layout':
        stageVisible = msg.stageVisible;
        pgVisible = msg.pgVisible;
        pgLeft = msg.pgLeft;
        pgTop = msg.pgTop;
        pgWidth = msg.pgWidth;
        pgHeight = msg.pgHeight;
        engine.set_stage_layout(msg.stageVisible, msg.stageCx, msg.stageFeetY, msg.stageScale, msg.stageClipTop);
        engine.set_playground_layout(msg.pgVisible, msg.pgLeft, msg.pgTop, msg.pgWidth, msg.pgHeight, msg.pgScale);
        engine.set_playground_owns_cursor(msg.pgOwnsCursor);
        engine.set_stage_walk(msg.stageWalkActive, msg.stageWalkPhase);
        engine.set_stage_patrol(msg.stagePatrol);
        engine.set_cursor_footprints(msg.cursorFootprints);
        checkExtrasNeed();
        ensureLoopRunning();
        break;

      case 'showcase':
        engine.set_showcase_state(
          msg.characterId,
          msg.idleMoveId,
          msg.transitionYaw,
          msg.transitionHop,
          msg.baseHeading,
          msg.outfitJson,
          msg.coatJson,
        );
        checkExtrasNeed();
        postDebug(true);
        break;

      case 'pointer_move':
        engine.pointer_move(msg.x, msg.y, msg.overText);
        break;

      case 'pointer_button':
        engine.pointer_button(msg.button, msg.down);
        break;

      case 'wheel':
        engine.wheel(msg.deltaY);
        break;

      case 'touch_tap':
        engine.touch_tap(msg.x, msg.y);
        break;

      case 'pg_pointer':
        engine.playground_pointer(msg.x, msg.y, msg.leftDown, msg.justPressed);
        break;

      case 'set_cursor_enabled':
        cursorEnabled = msg.enabled;
        engine.set_cursor_enabled(msg.enabled);
        ensureLoopRunning();
        break;

      case 'set_reduced_motion':
        engine.set_reduced_motion(msg.reduced);
        break;

      case 'set_paused':
        paused = msg.paused;
        if (paused) stopLoop();
        else ensureLoopRunning();
        break;

      case 'trigger_stage_hop':
        engine.trigger_stage_hop();
        break;

      case 'commit_extras': {
        extrasPrecompileMs = msg.precompileMs;
        const commitMs = engine.compile_extras_now();
        extrasCommitMs = Number(commitMs.toFixed(1));
        self.postMessage({
          type: 'extras_ready',
          precompileMs: extrasPrecompileMs,
          commitMs: extrasCommitMs,
          extrasCompileMs: Number(((extrasPrecompileMs ?? 0) + commitMs).toFixed(1)),
          debugJson: engine.debug_state_json(),
        });
        break;
      }

      case 'pg_action': {
        const a = msg.args ?? [];
        switch (msg.action) {
          case 'owns_cursor':
            engine.set_playground_owns_cursor(Boolean(a[0]));
            break;
          case 'set_character':
            engine.playground_set_character(String(a[0]));
            break;
          case 'toggle_garment':
            engine.playground_toggle_garment(String(a[0]), String(a[1]));
            break;
          case 'set_garment_color':
            engine.playground_set_garment_color(String(a[0]), Number(a[1]), String(a[2]));
            break;
          case 'apply_set':
            engine.playground_apply_set(String(a[0]));
            break;
          case 'random_outfit':
            engine.playground_random_outfit(Number(a[0]));
            break;
          case 'clear_outfit':
            engine.playground_clear_outfit();
            break;
          case 'set_coat_color':
            engine.playground_set_coat_color(String(a[0]), String(a[1]));
            break;
          case 'reset_coat':
            engine.playground_reset_coat();
            break;
          case 'feed':
            engine.playground_feed(Number(a[0]), Number(a[1]));
            break;
          case 'toggle_ball':
            engine.playground_toggle_ball(Number(a[0]));
            break;
          case 'try_idle_move':
            engine.playground_try_idle_move(String(a[0]));
            break;
        }
        checkExtrasNeed();
        self.postMessage({
          type: 'pg_state',
          pgStateJson: engine.playground_state_json(),
          debugJson: engine.debug_state_json(),
        });
        break;
      }
    }
  } catch (err) {
    self.postMessage({ type: 'error', error: String(err) });
  }
};

function reducedMotionInit(msg: InitMessage): void {
  cursorEnabled = msg.cursorEnabled;
}
