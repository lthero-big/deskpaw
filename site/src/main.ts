import initWasm, { DeskPawEngine, catalog_json } from './pkg/deskpaw_web.js';
import {
  CATEGORY_LABELS,
  COAT_SWATCHES,
  COLOR_SLOT_EN,
  COLOR_SLOT_LABEL_EN,
  COPY,
  DEFAULT_COUNTS,
  DETAIL_SWATCHES,
  GARMENT_NAME_EN,
  GARMENT_SWATCHES,
  HEAD_GROUP_LABELS,
  IDLE_MOVE_EN,
  SECTION_RANGES,
  SET_NAME_EN,
  SLOT_LABELS,
  STAGE_BEATS,
  type CatalogCounts,
  type CoatMap,
  type Lang,
  type OutfitMap,
  type StageBeat,
  type StageSection,
} from './data';
import { FxOverlay, type FootprintEvent, type PlaygroundFxState, type TrackStyle } from './fx';

declare global {
  interface Window {
    __DESKPAW_INLINE_WASM_B64__?: string;
    __DESKPAW_FALLBACKS__?: Record<string, string>;
    __DESKPAW_DEBUG__?: () => Record<string, unknown>;
  }
}

interface CatalogCategory {
  key: string;
  name: string;
}

interface CatalogColorSlot {
  key: string;
  label: string;
  default: string;
}

interface CatalogCharacter {
  id: string;
  name: string;
  zh_name: string;
  category: string;
  category_name: string;
  word: string;
  dressable: boolean;
  footprint: string;
  default_outfit: OutfitMap;
  color_slots: CatalogColorSlot[];
}

interface CatalogGarment {
  id: string;
  name: string;
  slot: string;
  group: string;
  hides_ears: boolean;
  uses_extras: boolean;
  requires: { slot: string; default: string | null } | null;
  colors: string[];
}

interface CatalogSet {
  id: string;
  name: string;
  outfit: OutfitMap;
}

interface CatalogIdleMove {
  id: string;
  name: string;
  group: string;
  duration: number;
}

interface FullCatalog {
  character_count: number;
  outfit_count: number;
  set_count: number;
  idle_move_count: number;
  act_count: number;
  demo_character_count?: number;
  demo_outfit_count?: number;
  coat_swatches?: string[];
  categories: CatalogCategory[];
  slots: string[];
  characters: CatalogCharacter[];
  outfits: CatalogGarment[];
  sets: CatalogSet[];
  idle_moves: CatalogIdleMove[];
}

interface PlaygroundState {
  character: string;
  outfit: OutfitMap;
  coat: CoatMap;
  ball: { present: boolean; x: number; y: number; spin: number; grabbed: boolean };
  food: { present: boolean; x?: number; y?: number; age?: number; eating_t?: number | null };
  pet: { x: number; y: number; act: string };
}

interface StageLayout {
  visible: boolean;
  cx: number;
  feetY: number;
  scale: number;
  clipTop: number;
  heroT: number;
}

interface StartupTimings {
  textPaintMs: number | null;
  staticCatMs: number | null;
  wasmLoadMs: number | null;
  shaderCompileMs: number | null;
  extrasCompileMs: number | null;
  extrasPrecompileMs: number | null;
  extrasCommitMs: number | null;
  liveCatMs: number | null;
}

interface ThumbAtlasManifest {
  cell: number;
  cols: number;
  rows: number;
  width: number;
  height: number;
  file: string;
  entries: Record<string, [number, number]>;
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

function smoothstep(x: number): number {
  const t = Math.max(0, Math.min(1, x));
  return t * t * (3 - 2 * t);
}

function parseHexRgb(hex: string): [number, number, number] {
  const h = hex.replace(/^#/, '');
  const n = parseInt(h, 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function lerpHex(a: string, b: string, t: number): string {
  const ca = parseHexRgb(a);
  const cb = parseHexRgb(b);
  const r = Math.round(lerp(ca[0], cb[0], t));
  const g = Math.round(lerp(ca[1], cb[1], t));
  const bl = Math.round(lerp(ca[2], cb[2], t));
  return `#${r.toString(16).padStart(2, '0')}${g.toString(16).padStart(2, '0')}${bl.toString(16).padStart(2, '0')}`.toUpperCase();
}

function lerpCoatMap(from: CoatMap, to: CoatMap, t: number): CoatMap {
  const out: CoatMap = {};
  for (const key of Object.keys(to)) {
    const start = from[key] ?? to[key];
    out[key] = lerpHex(start, to[key], t);
  }
  return out;
}

function nextTask(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

function waitForFirstPaint(): Promise<void> {
  return new Promise((resolve) => {
    let settled = false;
    const finish = () => {
      if (settled) return;
      settled = true;
      requestAnimationFrame(() => setTimeout(resolve, 0));
    };

    if (typeof performance !== 'undefined' && typeof performance.getEntriesByType === 'function') {
      const existing = performance.getEntriesByType('paint');
      if (existing.some((e) => e.name === 'first-contentful-paint')) {
        finish();
        return;
      }
    }

    let obs: PerformanceObserver | null = null;
    if (typeof PerformanceObserver !== 'undefined') {
      try {
        obs = new PerformanceObserver((list) => {
          if (list.getEntries().some((e) => e.name === 'first-contentful-paint')) {
            obs?.disconnect();
            finish();
          }
        });
        obs.observe({ type: 'paint', buffered: true });
      } catch {
        obs = null;
      }
    }

    setTimeout(() => {
      obs?.disconnect();
      finish();
    }, 1500);
  });
}

async function decodeWasmBase64Async(b64: string): Promise<ArrayBuffer> {
  try {
    const res = await fetch(`data:application/wasm;base64,${b64}`);
    return await res.arrayBuffer();
  } catch {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) {
      out[i] = bin.charCodeAt(i);
    }
    return out.buffer;
  }
}

function safeStorageGet(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function safeStorageSet(key: string, val: string): void {
  try {
    window.localStorage.setItem(key, val);
  } catch {
    // Ignore storage failures on restricted file:// origins.
  }
}

function fallbackUrl(id: string): string {
  if (window.__DESKPAW_FALLBACKS__ && window.__DESKPAW_FALLBACKS__[id]) {
    return window.__DESKPAW_FALLBACKS__[id];
  }
  return `./fallbacks/${id}.png`;
}

function setTextIfChanged(el: Element | null, text: string): boolean {
  if (el && el.textContent !== text) {
    el.textContent = text;
    return true;
  }
  return false;
}

function sideProfileHeading(baseHeading: number): number {
  return baseHeading > -Math.PI * 0.5 ? -0.38 : -Math.PI + 0.38;
}

function normalizeHexInput(raw: string): string | null {
  const cleaned = raw.trim().replace(/^#/, '');
  if (!/^[0-9a-fA-F]{6}$/.test(cleaned)) return null;
  return `#${cleaned.toUpperCase()}`;
}

class LandingApp {
  private lang: Lang = 'zh';
  private counts: CatalogCounts = { ...DEFAULT_COUNTS };
  private catalog: FullCatalog | null = null;
  private engine: DeskPawEngine | null = null;
  private worker: Worker | null = null;
  private compilerWorker: Worker | null = null;
  private workerBlobUrl: string | null = null;
  private wasmBytes: ArrayBuffer | null = null;
  private renderMode: 'worker' | 'main' | 'fallback' = 'worker';
  private extrasReady = false;
  private extrasCompilePending = false;
  private workerDebug: Record<string, unknown> | null = null;
  private workerAvgFrameMs = 0;
  private workerP95FrameMs = 0;
  private workerFrameCount = 0;
  private resScale = 1.0;
  private mainBaseDpr = 1.0;
  private mainScaleIdx = 0;
  private mainEmaIntervalMs = 16.67;
  private mainSlowFrames = 0;
  private mainFastFrames = 0;
  private mainLastScaleChangeMs = 0;
  private mainClearedIdle = false;
  private lastStagePatrol = false;
  private lastCursorFootprints = false;
  private lastStageWalkPhase = 0;
  private fx: FxOverlay | null = null;
  private webglFailed = false;
  private liveEngineReady = false;
  private cursorEnabled = true;
  private isCoarsePointer = window.matchMedia('(pointer: coarse)').matches;
  private reducedMotionQuery = window.matchMedia('(prefers-reduced-motion: reduce)');
  private reducedMotion = this.reducedMotionQuery.matches;
  private debugOverlayEnabled = new URLSearchParams(window.location.search).has('debug');

  /** Active beat index across all 17 unified sticky-stage beats (0..6 animals, 7..11 outfits, 12..16 actions). */
  private activeIndex = 0;
  private activeSection: StageSection = 'animals';
  private renderedPillsSection: StageSection | null = null;
  private lastScrollY = -1;
  private lastScrollChangeMs = 0;
  private scrollWalkTimer: number | null = null;
  private stageWalking = false;
  private stillTracked = false;
  private stillAnimalId = STAGE_BEATS[0].characterId;
  private lastStillStyleKey = '';
  private lastUiStateKey = '';
  private lastWipeStateKey = '';
  private currentStage: StageLayout = {
    visible: true,
    cx: window.innerWidth * 0.5,
    feetY: window.innerHeight * 0.55,
    scale: 1.8,
    clipTop: 0,
    heroT: 0,
  };

  // Playground UI state
  private pgTab: 'animals' | 'wardrobe' | 'coat' = 'animals';
  private pgCategory = 'all';
  private pgSlot = 'head';
  private pgHeadGroup = 'all';
  private pgCoatSlotIdx = 0;
  private pgGarmentColorIdx = 0;
  private pgState: PlaygroundState = {
    character: 'marmalade',
    outfit: {},
    coat: {},
    ball: { present: false, x: 0, y: 0, spin: 0, grabbed: false },
    food: { present: false },
    pet: { x: 200, y: 200, act: 'Idle' },
  };
  private pgArenaRect: { visible: boolean; left: number; top: number; width: number; height: number } = {
    visible: false,
    left: 0,
    top: 0,
    width: 400,
    height: 360,
  };
  private pgDragging = false;
  private pgThumbActivated = false;
  private pgOwnsCursor = false;

  // Build-time sprite atlas (lazy-loaded only when approaching Playground)
  private thumbAtlas: ThumbAtlasManifest | null = null;
  private thumbAtlasUrl: string | null = null;
  private thumbAtlasLoading = false;
  private thumbAtlasReady = false;

  private rafId: number | null = null;
  private fxRafId: number | null = null;
  private lastFxMs = 0;
  private latestPgFx: PlaygroundFxState | null = null;
  private lastFrameMs = 0;
  private frameTimes: number[] = [];
  private backendInfo = '';
  private timings: StartupTimings = {
    textPaintMs: null,
    staticCatMs: null,
    wasmLoadMs: null,
    shaderCompileMs: null,
    extrasCompileMs: null,
    extrasPrecompileMs: null,
    extrasCommitMs: null,
    liveCatMs: null,
  };
  private debugEl: HTMLDivElement | null = null;

  // Cached DOM references
  private readonly canvas = document.getElementById('pet-canvas') as HTMLCanvasElement;
  private readonly fxCanvas = document.getElementById('fx-canvas') as HTMLCanvasElement;
  private readonly backdropWipe = document.getElementById('color-backdrop-wipe') as HTMLDivElement;
  private readonly pointerDot = document.getElementById('pointer-dot') as HTMLDivElement;
  private readonly themeMeta = document.getElementById('theme-color-meta') as HTMLMetaElement;
  private readonly topBar = document.querySelector('.top-bar') as HTMLElement;
  private readonly heroAnchor = document.getElementById('hero-stage-anchor') as HTMLDivElement;
  private readonly showcaseSticky = document.querySelector('.showcase-sticky') as HTMLDivElement;
  private readonly showcaseAnchor = document.getElementById('showcase-stage-anchor') as HTMLDivElement;
  private readonly showcaseStageWrap = document.querySelector('.showcase-stage-wrap') as HTMLDivElement;
  private readonly showcaseTop = document.querySelector('.showcase-top') as HTMLDivElement;
  private readonly showcaseTrack = document.getElementById('animals') as HTMLElement;
  private readonly showcaseTitle = document.getElementById('showcase-title') as HTMLHeadingElement;
  private readonly showcaseTitleWipe = document.getElementById('showcase-title-wipe') as HTMLDivElement;
  private readonly stagePills = document.getElementById('animal-pills') as HTMLElement;
  private readonly trackSwitcher = document.getElementById('track-switcher') as HTMLDivElement;
  private readonly cursorToggle = document.getElementById('cursor-toggle') as HTMLButtonElement;
  private readonly langToggle = document.getElementById('lang-toggle') as HTMLButtonElement;
  private readonly hopBtn = document.getElementById('hop-btn') as HTMLButtonElement;
  private readonly modeNotice = document.getElementById('mode-notice') as HTMLParagraphElement;
  private readonly heroFallbackImg = document.getElementById('hero-fallback-img') as HTMLImageElement;
  private readonly showcaseFallbackImg = document.getElementById('showcase-fallback-img') as HTMLImageElement;

  // Playground DOM references
  private readonly pgSection = document.getElementById('playground') as HTMLElement;
  private readonly pgArena = document.getElementById('pg-arena') as HTMLDivElement;
  private readonly pgFallbackImg = document.getElementById('pg-fallback-img') as HTMLImageElement;
  private readonly pgActivePetName = document.getElementById('pg-active-pet-name') as HTMLSpanElement;
  private readonly pgFeedBtn = document.getElementById('pg-feed-btn') as HTMLButtonElement;
  private readonly pgBallBtn = document.getElementById('pg-ball-btn') as HTMLButtonElement;
  private readonly pgRandomBtn = document.getElementById('pg-random-btn') as HTMLButtonElement;
  private readonly pgClearBtn = document.getElementById('pg-clear-btn') as HTMLButtonElement;
  private readonly pgMovesList = document.getElementById('pg-moves-list') as HTMLDivElement;
  private readonly pgCategoryFilters = document.getElementById('pg-category-filters') as HTMLDivElement;
  private readonly pgAnimalGrid = document.getElementById('pg-animal-grid') as HTMLDivElement;
  private readonly pgSlotFilters = document.getElementById('pg-slot-filters') as HTMLDivElement;
  private readonly pgHeadGroupFilters = document.getElementById('pg-head-group-filters') as HTMLDivElement;
  private readonly pgGarmentGrid = document.getElementById('pg-garment-grid') as HTMLDivElement;
  private readonly pgGarmentColorEditor = document.getElementById('pg-garment-color-editor') as HTMLDivElement;
  private readonly pgCoatEditor = document.getElementById('pg-coat-editor') as HTMLDivElement;

  constructor() {
    const savedLang = safeStorageGet('deskpaw-lang');
    if (savedLang === 'en' || savedLang === 'zh') {
      this.lang = savedLang;
    } else if (navigator.language && !navigator.language.toLowerCase().startsWith('zh')) {
      this.lang = 'en';
    }
    try {
      this.fx = new FxOverlay(this.fxCanvas);
    } catch {
      this.fx = null;
    }
    this.observeFirstPaint();
  }

  private observeFirstPaint(): void {
    const existing = performance.getEntriesByType('paint').find((e) => e.name === 'first-contentful-paint');
    if (existing) {
      this.timings.textPaintMs = Math.round(existing.startTime);
    }
    if (typeof PerformanceObserver !== 'undefined') {
      try {
        const obs = new PerformanceObserver((list) => {
          for (const entry of list.getEntries()) {
            if (entry.name === 'first-contentful-paint') {
              this.timings.textPaintMs = Math.round(entry.startTime);
              this.renderDebugPanel();
              obs.disconnect();
            }
          }
        });
        obs.observe({ type: 'paint', buffered: true });
      } catch {
        // Ignore unsupported buffered paint observer.
      }
    }
  }

  private trackStaticHeroCatPaint(): void {
    const markDecoded = () => {
      const done = () => {
        requestAnimationFrame(() => {
          if (this.timings.staticCatMs === null) {
            this.timings.staticCatMs = Math.round(performance.now());
            this.renderDebugPanel();
          }
        });
      };
      if (typeof this.heroFallbackImg.decode === 'function') {
        this.heroFallbackImg.decode().then(done, done);
      } else {
        done();
      }
    };

    if (window.__DESKPAW_FALLBACKS__?.marmalade && this.heroFallbackImg.src !== window.__DESKPAW_FALLBACKS__.marmalade) {
      this.heroFallbackImg.src = window.__DESKPAW_FALLBACKS__.marmalade;
    }
    if (this.heroFallbackImg.complete && this.heroFallbackImg.naturalWidth > 0) {
      markDecoded();
    } else {
      this.heroFallbackImg.addEventListener('load', markDecoded, { once: true });
    }
  }

  async start(): Promise<void> {
    this.buildSectionPills('animals');
    this.applyLanguage();
    this.applyCursorClass();
    this.applyReducedMotionState();
    this.bindEvents();
    this.exposeDebug();
    this.trackStaticHeroCatPaint();
    this.lastScrollY = window.scrollY;
    this.updateShowcaseFromScroll();
    if (this.debugOverlayEnabled) {
      this.createDebugPanel();
    }

    await waitForFirstPaint();

    try {
      const wasmStart = performance.now();
      const inlineWasm =
        window.__DESKPAW_INLINE_WASM_B64__ ??
        document.getElementById('deskpaw-wasm-b64')?.textContent?.trim();
      let wasmBytes: ArrayBuffer;
      if (inlineWasm) {
        wasmBytes = await decodeWasmBase64Async(inlineWasm);
        await nextTask();
      } else {
        const resp = await fetch('./pkg/deskpaw_web_bg.wasm');
        if (!resp.ok) {
          throw new Error(`WASM HTTP ${resp.status}`);
        }
        wasmBytes = await resp.arrayBuffer();
      }
      this.wasmBytes = wasmBytes;
      this.timings.wasmLoadMs = Math.round(performance.now() - wasmStart);
      this.renderDebugPanel();

      const startedInWorker = await this.tryStartInWorker(wasmBytes);
      if (!startedInWorker) {
        await this.startOnMainThread(wasmBytes);
      }
    } catch (err) {
      console.warn('DeskPaw WebGL/WebGPU fallback activated:', err);
      this.activateFallback();
    }
  }

  private getWorkerScriptUrl(): string | null {
    const inlineWorker = document.getElementById('deskpaw-worker-js')?.textContent;
    if (inlineWorker && inlineWorker.trim().length > 0) {
      if (!this.workerBlobUrl) {
        const blob = new Blob([inlineWorker], { type: 'application/javascript' });
        this.workerBlobUrl = URL.createObjectURL(blob);
      }
      return this.workerBlobUrl;
    }
    return './render-worker.js';
  }

  private hasEngine(): boolean {
    return this.worker !== null || this.engine !== null;
  }

  private applyCatalog(rawCatalog: FullCatalog): void {
    this.catalog = rawCatalog;
    const nextCounts: CatalogCounts = {
      characters: rawCatalog.character_count,
      outfits: rawCatalog.outfit_count,
      sets: rawCatalog.set_count,
      idleMoves: rawCatalog.idle_move_count,
      acts: rawCatalog.act_count,
    };
    const countsChanged =
      nextCounts.characters !== this.counts.characters ||
      nextCounts.outfits !== this.counts.outfits ||
      nextCounts.sets !== this.counts.sets ||
      nextCounts.idleMoves !== this.counts.idleMoves ||
      nextCounts.acts !== this.counts.acts;
    this.counts = nextCounts;
    if (countsChanged) {
      this.applyLanguage();
    }
    this.renderPlaygroundControls();
  }

  private async tryStartInWorker(wasmBytes: ArrayBuffer): Promise<boolean> {
    if (
      typeof Worker !== 'function' ||
      typeof OffscreenCanvas !== 'function' ||
      typeof this.canvas.transferControlToOffscreen !== 'function'
    ) {
      return false;
    }
    const workerUrl = this.getWorkerScriptUrl();
    if (!workerUrl) return false;

    let worker: Worker;
    try {
      worker = new Worker(workerUrl);
    } catch (err) {
      console.warn('DeskPaw Worker unavailable, falling back to main thread:', err);
      return false;
    }

    const baseDpr = Math.min(2.0, Math.max(1, window.devicePixelRatio || 1));
    this.fx?.resize(window.innerWidth, window.innerHeight, baseDpr);
    const pw = Math.max(1, Math.round(window.innerWidth * baseDpr));
    const ph = Math.max(1, Math.round(window.innerHeight * baseDpr));
    this.canvas.width = pw;
    this.canvas.height = ph;

    let offscreen: OffscreenCanvas;
    try {
      offscreen = this.canvas.transferControlToOffscreen();
    } catch (err) {
      worker.terminate();
      console.warn('OffscreenCanvas transfer failed, falling back to main thread:', err);
      return false;
    }

    this.worker = worker;
    this.renderMode = 'worker';

    const initialPointer = !this.isCoarsePointer
      ? {
          x: Math.min(window.innerWidth - 96, window.innerWidth * 0.74),
          y: Math.max(110, window.innerHeight * 0.36),
        }
      : null;

    return await new Promise<boolean>((resolve, reject) => {
      let settled = false;
      worker.onerror = (ev) => {
        if (!settled) {
          settled = true;
          worker.terminate();
          this.worker = null;
          reject(new Error(ev.message || 'Render worker error'));
        }
      };
      worker.onmessage = (ev: MessageEvent) => {
        const msg = ev.data;
        if (!msg || typeof msg !== 'object') return;
        switch (msg.type) {
          case 'ready': {
            this.backendInfo = String(msg.backend || '');
            this.timings.shaderCompileMs = typeof msg.shaderCompileMs === 'number' ? msg.shaderCompileMs : null;
            this.resScale = typeof msg.resScale === 'number' ? msg.resScale : 1.0;
            if (typeof msg.catalogJson === 'string') {
              this.applyCatalog(JSON.parse(msg.catalogJson) as FullCatalog);
            }
            if (typeof msg.pgStateJson === 'string') {
              this.pgState = JSON.parse(msg.pgStateJson) as PlaygroundState;
            }
            if (typeof msg.debugJson === 'string') {
              this.workerDebug = JSON.parse(msg.debugJson) as Record<string, unknown>;
            }
            this.syncPlaygroundUiState();
            this.updateShowcaseFromScroll();
            this.renderDebugPanel();
            if (!settled) {
              settled = true;
              resolve(true);
            }
            break;
          }
          case 'first_frame': {
            if (typeof msg.debugJson === 'string') {
              this.workerDebug = JSON.parse(msg.debugJson) as Record<string, unknown>;
            }
            if (typeof msg.resScale === 'number') this.resScale = msg.resScale;
            if (this.timings.liveCatMs === null) {
              this.liveEngineReady = true;
              this.timings.liveCatMs = Math.round(performance.now());
              requestAnimationFrame(() => {
                document.body.classList.add('live-engine-ready');
              });
              this.renderDebugPanel();
            }
            break;
          }
          case 'need_extras': {
            this.startBackgroundExtrasCompile();
            break;
          }
          case 'extras_ready': {
            this.extrasReady = true;
            this.extrasCompilePending = false;
            this.timings.extrasPrecompileMs = typeof msg.precompileMs === 'number' ? msg.precompileMs : null;
            this.timings.extrasCommitMs = typeof msg.commitMs === 'number' ? msg.commitMs : null;
            this.timings.extrasCompileMs = typeof msg.extrasCompileMs === 'number' ? msg.extrasCompileMs : null;
            if (typeof msg.debugJson === 'string') {
              this.workerDebug = JSON.parse(msg.debugJson) as Record<string, unknown>;
            }
            this.renderDebugPanel();
            break;
          }
          case 'pg_state': {
            if (typeof msg.pgStateJson === 'string') {
              this.pgState = JSON.parse(msg.pgStateJson) as PlaygroundState;
              this.syncPlaygroundUiState();
            }
            if (typeof msg.debugJson === 'string') {
              this.workerDebug = JSON.parse(msg.debugJson) as Record<string, unknown>;
            }
            break;
          }
          case 'tick_fx': {
            if (this.fx) {
              if (typeof msg.printsJson === 'string') {
                const events = JSON.parse(msg.printsJson) as FootprintEvent[];
                this.fx.pushPrints(events);
              }
              this.latestPgFx = (msg.pgFx as PlaygroundFxState | null) ?? null;
              if (this.latestPgFx) {
                this.pgState.ball = this.latestPgFx.ball;
                this.pgState.food = this.latestPgFx.food;
              }
              this.ensureFxLoop();
            }
            break;
          }
          case 'debug': {
            if (typeof msg.debugJson === 'string') {
              this.workerDebug = JSON.parse(msg.debugJson) as Record<string, unknown>;
            }
            if (typeof msg.extrasReady === 'boolean') this.extrasReady = msg.extrasReady;
            if (typeof msg.avgFrameMs === 'number') this.workerAvgFrameMs = msg.avgFrameMs;
            if (typeof msg.p95FrameMs === 'number') this.workerP95FrameMs = msg.p95FrameMs;
            if (typeof msg.frameCount === 'number') this.workerFrameCount = msg.frameCount;
            if (typeof msg.resScale === 'number') this.resScale = msg.resScale;
            if (this.debugOverlayEnabled) {
              this.renderDebugPanel();
            }
            break;
          }
          case 'error': {
            const err = new Error(String(msg.error || 'Worker WebGL error'));
            if (!settled) {
              settled = true;
              worker.terminate();
              this.worker = null;
              reject(err);
            } else {
              console.warn('DeskPaw Worker runtime error:', err);
            }
            break;
          }
        }
      };

      const transferCopy = wasmBytes.slice(0);
      worker.postMessage(
        {
          type: 'init',
          canvas: offscreen,
          wasmBytes: transferCopy,
          cssW: window.innerWidth,
          cssH: window.innerHeight,
          dpr: baseDpr,
          reducedMotion: this.reducedMotion,
          cursorEnabled: this.cursorEnabled,
          initialPointer,
        },
        [offscreen, transferCopy],
      );
    });
  }

  private startBackgroundExtrasCompile(): void {
    if (this.extrasReady || this.extrasCompilePending || !this.worker) return;
    this.extrasCompilePending = true;
    const workerUrl = this.getWorkerScriptUrl();
    if (!workerUrl || !this.wasmBytes || typeof OffscreenCanvas !== 'function') {
      this.worker.postMessage({ type: 'commit_extras', precompileMs: 0 });
      return;
    }

    let compiler: Worker;
    try {
      compiler = new Worker(workerUrl);
    } catch {
      this.worker.postMessage({ type: 'commit_extras', precompileMs: 0 });
      return;
    }
    this.compilerWorker = compiler;

    const finish = (precompileMs: number) => {
      if (this.compilerWorker === compiler) {
        this.compilerWorker = null;
      }
      compiler.terminate();
      this.worker?.postMessage({ type: 'commit_extras', precompileMs });
    };

    compiler.onerror = () => finish(0);
    compiler.onmessage = (ev: MessageEvent) => {
      const m = ev.data;
      if (m?.type === 'extras_precompiled') {
        finish(typeof m.compileMs === 'number' ? m.compileMs : 0);
      } else if (m?.type === 'error') {
        finish(0);
      }
    };

    const tiny = new OffscreenCanvas(1, 1);
    const copy = this.wasmBytes.slice(0);
    compiler.postMessage({ type: 'compile_extras', canvas: tiny, wasmBytes: copy }, [tiny, copy]);
  }

  private async startOnMainThread(wasmBytes: ArrayBuffer): Promise<void> {
    this.renderMode = 'main';
    await initWasm({ module_or_path: wasmBytes.slice(0) });
    this.applyCatalog(JSON.parse(catalog_json()) as FullCatalog);
    await nextTask();

    this.resizeCanvas();
    this.engine = await DeskPawEngine.create(this.canvas);
    this.backendInfo = this.engine.backend_info();
    this.timings.shaderCompileMs = Math.round(this.engine.shader_compile_ms());
    this.renderDebugPanel();

    const effectiveDpr = Math.min(2.0, Math.max(0.55, this.mainBaseDpr * this.resScale));
    this.engine.resize(window.innerWidth, window.innerHeight, effectiveDpr);
    this.engine.set_reduced_motion(this.reducedMotion);
    this.engine.set_cursor_enabled(this.cursorEnabled);
    this.pgState = JSON.parse(this.engine.playground_state_json()) as PlaygroundState;
    this.syncPlaygroundUiState();
    this.updateShowcaseFromScroll();

    if (!this.isCoarsePointer) {
      const ix = Math.min(window.innerWidth - 96, window.innerWidth * 0.74);
      const iy = Math.max(110, window.innerHeight * 0.36);
      this.engine.pointer_move(ix, iy, false);
    }

    await nextTask();
    this.scheduleNextFrame();
  }

  private checkMainExtrasCompile(): void {
    if (!this.engine || this.extrasReady || this.extrasCompilePending) return;
    if (!this.engine.needs_extras_compile()) return;
    this.extrasCompilePending = true;
    // Main-thread fallback: defer compile to next macrotask so current scroll/paint frame finishes first.
    setTimeout(() => {
      if (!this.engine) return;
      const ms = this.engine.compile_extras_now();
      this.extrasReady = this.engine.extras_pipeline_created();
      this.extrasCompilePending = false;
      this.timings.extrasCompileMs = Number(ms.toFixed(1));
      this.timings.extrasCommitMs = Number(ms.toFixed(1));
      this.renderDebugPanel();
    }, 16);
  }

  private sendPgAction(action: string, ...args: unknown[]): void {
    if (this.worker) {
      this.worker.postMessage({ type: 'pg_action', action, args });
      return;
    }
    if (!this.engine) return;
    switch (action) {
      case 'owns_cursor':
        this.engine.set_playground_owns_cursor(Boolean(args[0]));
        break;
      case 'set_character':
        this.pgState = JSON.parse(this.engine.playground_set_character(String(args[0]))) as PlaygroundState;
        break;
      case 'toggle_garment':
        this.pgState = JSON.parse(this.engine.playground_toggle_garment(String(args[0]), String(args[1]))) as PlaygroundState;
        break;
      case 'set_garment_color':
        this.pgState = JSON.parse(
          this.engine.playground_set_garment_color(String(args[0]), Number(args[1]), String(args[2])),
        ) as PlaygroundState;
        break;
      case 'apply_set':
        this.pgState = JSON.parse(this.engine.playground_apply_set(String(args[0]))) as PlaygroundState;
        break;
      case 'random_outfit':
        this.pgState = JSON.parse(this.engine.playground_random_outfit(Number(args[0]))) as PlaygroundState;
        break;
      case 'clear_outfit':
        this.pgState = JSON.parse(this.engine.playground_clear_outfit()) as PlaygroundState;
        break;
      case 'set_coat_color':
        this.pgState = JSON.parse(this.engine.playground_set_coat_color(String(args[0]), String(args[1]))) as PlaygroundState;
        break;
      case 'reset_coat':
        this.pgState = JSON.parse(this.engine.playground_reset_coat()) as PlaygroundState;
        break;
      case 'feed':
        this.engine.playground_feed(Number(args[0]), Number(args[1]));
        this.pgState = JSON.parse(this.engine.playground_state_json()) as PlaygroundState;
        break;
      case 'toggle_ball':
        this.engine.playground_toggle_ball(Number(args[0]));
        this.pgState = JSON.parse(this.engine.playground_state_json()) as PlaygroundState;
        break;
      case 'try_idle_move':
        this.engine.playground_try_idle_move(String(args[0]));
        break;
    }
    this.checkMainExtrasCompile();
    this.syncPlaygroundUiState();
  }

  private ensureFxLoop(): void {
    if (!this.fx || this.renderMode !== 'worker' || document.hidden) return;
    if (this.fxRafId !== null) return;
    this.lastFxMs = performance.now();
    this.fxRafId = requestAnimationFrame(this.fxTick);
  }

  private fxTick = (now: number): void => {
    this.fxRafId = null;
    if (!this.fx || document.hidden) return;
    const dt = Math.min(0.05, Math.max(0.001, (now - this.lastFxMs) / 1000));
    this.lastFxMs = now;
    const pgFx =
      this.latestPgFx && this.pgArenaRect.visible
        ? {
            ...this.latestPgFx,
            left: this.pgArenaRect.left,
            top: this.pgArenaRect.top,
            width: this.pgArenaRect.width,
            height: this.pgArenaRect.height,
          }
        : null;
    this.fx.stepAndDraw(dt, pgFx);
    const hasPgFx = Boolean(pgFx && (pgFx.ball.present || pgFx.food.present));
    if (this.fx.activePrintCount > 0 || hasPgFx) {
      this.fxRafId = requestAnimationFrame(this.fxTick);
    }
  };

  private restoreStaticStillToHeroAnchor(): void {
    if (!this.stillTracked) return;
    this.stillTracked = false;
    this.lastStillStyleKey = '';
    this.heroFallbackImg.classList.remove('still-stage-tracked');
    this.heroFallbackImg.style.left = '';
    this.heroFallbackImg.style.top = '';
    this.heroFallbackImg.style.width = '';
    this.heroFallbackImg.style.height = '';
    this.heroFallbackImg.style.clipPath = '';
    this.heroFallbackImg.style.display = '';
    if (this.heroFallbackImg.parentElement !== this.heroAnchor) {
      this.heroAnchor.appendChild(this.heroFallbackImg);
    }
    this.stillAnimalId = STAGE_BEATS[0].characterId;
    this.heroFallbackImg.src = fallbackUrl(STAGE_BEATS[0].characterId);
  }

  private updateStaticStillPosition(stage: StageLayout, animalId: string, hop: number): void {
    if (this.liveEngineReady || this.webglFailed) return;
    if (this.reducedMotion) {
      this.restoreStaticStillToHeroAnchor();
      return;
    }
    if (!this.stillTracked && window.scrollY <= 0.5) {
      return;
    }

    if (!this.stillTracked) {
      this.stillTracked = true;
      this.heroFallbackImg.classList.add('still-stage-tracked');
      if (this.heroFallbackImg.parentElement !== document.body) {
        document.body.insertBefore(this.heroFallbackImg, this.canvas);
      }
    }

    const width = 240 * stage.scale;
    const height = 220 * stage.scale;
    const hopLiftPx = hop * 38 * stage.scale;
    const left = stage.cx - 120 * stage.scale;
    const top = stage.feetY - hopLiftPx - 162 * stage.scale;
    const clipInset = stage.clipTop > top ? Math.max(0, stage.clipTop - top) : 0;
    const clipPath = clipInset > 0.5 ? `inset(${clipInset.toFixed(1)}px 0 0 0)` : 'none';
    const display = stage.visible ? 'block' : 'none';
    const styleKey = `${display}|${left.toFixed(1)}|${top.toFixed(1)}|${width.toFixed(1)}|${height.toFixed(1)}|${clipPath}`;

    if (styleKey !== this.lastStillStyleKey) {
      this.lastStillStyleKey = styleKey;
      this.heroFallbackImg.style.display = display;
      this.heroFallbackImg.style.left = `${left.toFixed(2)}px`;
      this.heroFallbackImg.style.top = `${top.toFixed(2)}px`;
      this.heroFallbackImg.style.width = `${width.toFixed(2)}px`;
      this.heroFallbackImg.style.height = `${height.toFixed(2)}px`;
      this.heroFallbackImg.style.clipPath = clipPath;
    }

    if (animalId !== this.stillAnimalId) {
      this.stillAnimalId = animalId;
      this.heroFallbackImg.src = fallbackUrl(animalId);
      const found = STAGE_BEATS.find((b) => b.characterId === animalId);
      if (found) {
        this.heroFallbackImg.alt = found[this.lang].name;
      }
    }
  }

  private activateFallback(): void {
    this.webglFailed = true;
    this.renderMode = 'fallback';
    this.cursorEnabled = false;
    this.worker?.terminate();
    this.worker = null;
    this.compilerWorker?.terminate();
    this.compilerWorker = null;
    this.restoreStaticStillToHeroAnchor();
    this.heroFallbackImg.src = fallbackUrl(STAGE_BEATS[0].characterId);
    this.showcaseFallbackImg.src = fallbackUrl(STAGE_BEATS[this.activeIndex]?.characterId ?? 'marmalade');
    this.pgFallbackImg.src = fallbackUrl(this.pgState.character);
    document.body.classList.add('webgl-fallback');
    this.applyCursorClass();
    this.cursorToggle.disabled = true;
    this.cursorToggle.setAttribute('aria-checked', 'false');
    this.hopBtn.disabled = true;
    const syncBadge = document.getElementById('pg-sync-badge');
    if (syncBadge) syncBadge.hidden = true;
    this.pgFeedBtn.disabled = true;
    this.pgBallBtn.disabled = true;
    this.pgRandomBtn.disabled = true;
    this.pgClearBtn.disabled = true;
    this.applyLanguage();
    this.renderPlaygroundControls();
    this.syncFallbackPlaygroundControls();
    this.updateShowcaseFromScroll();
    this.renderDebugPanel();
  }

  private syncFallbackPlaygroundControls(): void {
    if (!this.webglFailed) return;
    const deckFallback = document.getElementById('pg-deck-fallback');
    if (deckFallback) {
      deckFallback.textContent = COPY[this.lang].playground.deckFallbackHint;
      deckFallback.hidden = false;
    }
    this.pgSection
      .querySelectorAll<HTMLButtonElement | HTMLInputElement>(
        '.pg-btn, .move-chip, .deck-tab, .filter-chip, .sub-chip, .thumb-card, .part-pill, .swatch-btn, .coat-reset-btn, input',
      )
      .forEach((el) => {
        el.disabled = true;
      });
  }

  private buildSectionPills(section: StageSection): boolean {
    if (this.renderedPillsSection === section && this.stagePills.children.length > 0) {
      return false;
    }
    this.renderedPillsSection = section;
    const { start, end } = SECTION_RANGES[section];
    this.stagePills.innerHTML = '';
    for (let idx = start; idx <= end; idx++) {
      const beat = STAGE_BEATS[idx];
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'animal-pill';
      btn.dataset.index = String(idx);
      btn.dataset.beat = beat.id;
      const isCurrent = idx === this.activeIndex;
      btn.setAttribute('aria-current', isCurrent ? 'true' : 'false');
      btn.classList.toggle('is-active', isCurrent);
      btn.innerHTML = `<span class="pill-num">${beat.indexLabel}</span><span class="pill-name">${beat[this.lang].name}</span>`;
      btn.addEventListener('click', () => this.selectBeat(idx));
      this.stagePills.appendChild(btn);
    }
    return true;
  }

  private selectBeat(index: number): void {
    const clamped = Math.max(0, Math.min(STAGE_BEATS.length - 1, index));
    if (this.reducedMotion) {
      this.activeIndex = clamped;
      this.applyWipeState(clamped, clamped, 0, clamped);
      this.pushShowcaseToEngine(STAGE_BEATS[clamped], 0, 0, STAGE_BEATS[clamped].coat);
      return;
    }
    const trackTop = this.showcaseTrack.offsetTop;
    const scrollable = Math.max(1, this.showcaseTrack.offsetHeight - window.innerHeight);
    const targetY = trackTop + (clamped / (STAGE_BEATS.length - 1)) * scrollable;
    window.scrollTo({ top: targetY, behavior: 'smooth' });
  }

  private bindEvents(): void {
    this.cursorToggle.addEventListener('click', () => {
      if (this.webglFailed) return;
      this.cursorEnabled = !this.cursorEnabled;
      if (this.worker) {
        this.worker.postMessage({ type: 'set_cursor_enabled', enabled: this.cursorEnabled });
      } else {
        this.engine?.set_cursor_enabled(this.cursorEnabled);
        this.ensureMainLoop();
      }
      this.applyCursorClass();
      this.applyLanguage();
    });

    this.langToggle.addEventListener('click', () => {
      this.lang = this.lang === 'zh' ? 'en' : 'zh';
      safeStorageSet('deskpaw-lang', this.lang);
      this.applyLanguage();
      this.renderPlaygroundControls();
      this.updateShowcaseFromScroll();
      this.renderDebugPanel();
    });

    this.hopBtn.addEventListener('click', () => {
      if (this.worker) this.worker.postMessage({ type: 'trigger_stage_hop' });
      else this.engine?.trigger_stage_hop();
    });

    // Top-bar chapter jump buttons
    document.querySelectorAll<HTMLButtonElement>('#chapter-nav button[data-jump]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const sec = btn.dataset.jump as StageSection;
        if (sec && SECTION_RANGES[sec]) {
          this.selectBeat(SECTION_RANGES[sec].start);
        }
      });
    });

    // Footprint style switcher in Actions chapter
    this.trackSwitcher.querySelectorAll<HTMLButtonElement>('.track-chip').forEach((btn) => {
      btn.addEventListener('click', () => {
        const style = btn.dataset.track as TrackStyle;
        if (!style || !this.fx) return;
        this.fx.setTrackStyle(style);
        this.trackSwitcher.querySelectorAll<HTMLButtonElement>('.track-chip').forEach((b) => {
          b.classList.toggle('is-active', b.dataset.track === style);
        });
      });
    });

    // Playground deck tabs
    document.querySelectorAll<HTMLButtonElement>('.deck-tab').forEach((tabBtn) => {
      tabBtn.addEventListener('click', () => {
        const next = tabBtn.dataset.tab as 'animals' | 'wardrobe' | 'coat';
        if (!next || next === this.pgTab) return;
        this.pgTab = next;
        document.querySelectorAll<HTMLButtonElement>('.deck-tab').forEach((b) => {
          const on = b.dataset.tab === next;
          b.classList.toggle('is-active', on);
          b.setAttribute('aria-selected', on ? 'true' : 'false');
        });
        document.getElementById('panel-animals')!.hidden = next !== 'animals';
        document.getElementById('panel-wardrobe')!.hidden = next !== 'wardrobe';
        document.getElementById('panel-coat')!.hidden = next !== 'coat';
        this.pgThumbActivated = true;
        this.queueVisibleThumbnails();
      });
    });

    // Playground action buttons
    this.pgFeedBtn.addEventListener('click', () => {
      if (!this.hasEngine()) return;
      this.sendPgAction('owns_cursor', true);
      const x = this.pgArenaRect.width * (0.28 + Math.random() * 0.44);
      const y = this.pgArenaRect.height * (0.62 + Math.random() * 0.18);
      this.sendPgAction('feed', x, y);
    });

    this.pgBallBtn.addEventListener('click', () => {
      if (!this.hasEngine()) return;
      this.sendPgAction('owns_cursor', true);
      this.sendPgAction('toggle_ball', performance.now() + Math.random() * 9999);
    });

    this.pgRandomBtn.addEventListener('click', () => {
      if (!this.hasEngine()) return;
      this.sendPgAction('owns_cursor', true);
      this.sendPgAction('random_outfit', Date.now() + Math.random() * 1_000_000);
    });

    this.pgClearBtn.addEventListener('click', () => {
      if (!this.hasEngine()) return;
      this.sendPgAction('owns_cursor', true);
      this.sendPgAction('clear_outfit');
    });

    // Playground arena pointer events (grab/pet/drag pet or grab/fling yarn ball)
    const forwardArenaPointer = (e: PointerEvent, leftDown: boolean, justPressed: boolean) => {
      if (!this.hasEngine()) return;
      const rect = this.pgArena.getBoundingClientRect();
      const ax = e.clientX - rect.left;
      const ay = e.clientY - rect.top;
      if (this.worker) {
        this.worker.postMessage({ type: 'pg_pointer', x: ax, y: ay, leftDown, justPressed });
      } else {
        this.engine?.playground_pointer(ax, ay, leftDown, justPressed);
      }
    };

    this.pgArena.addEventListener('pointerdown', (e: PointerEvent) => {
      if (e.button !== 0 && e.pointerType !== 'touch') return;
      this.pgDragging = true;
      this.sendPgAction('owns_cursor', true);
      forwardArenaPointer(e, true, true);
    });

    window.addEventListener(
      'pointermove',
      (e: PointerEvent) => {
        if (this.pgDragging) {
          forwardArenaPointer(e, true, false);
        } else if (this.pgArenaRect.visible) {
          const r = this.pgArenaRect;
          if (e.clientX >= r.left && e.clientX <= r.left + r.width && e.clientY >= r.top && e.clientY <= r.top + r.height) {
            forwardArenaPointer(e, false, false);
          }
        }
        if (e.pointerType === 'touch') return;
        this.isCoarsePointer = false;
        this.applyCursorClass();
        const overText = this.isOverSelectableText(e.target);
        const overInteractive = this.isOverInteractive(e.target);
        this.pointerDot.style.transform = `translate3d(${e.clientX}px, ${e.clientY}px, 0)`;
        this.pointerDot.classList.toggle('is-hovering', overInteractive);
        document.body.classList.add('pointer-visible');
        if (this.worker) {
          this.worker.postMessage({ type: 'pointer_move', x: e.clientX, y: e.clientY, overText: overText || overInteractive });
        } else {
          this.engine?.pointer_move(e.clientX, e.clientY, overText || overInteractive);
        }
      },
      { passive: true },
    );

    window.addEventListener('pointerdown', (e: PointerEvent) => {
      if (e.pointerType === 'touch') {
        this.isCoarsePointer = true;
        this.applyCursorClass();
        if (this.worker) this.worker.postMessage({ type: 'touch_tap', x: e.clientX, y: e.clientY });
        else this.engine?.touch_tap(e.clientX, e.clientY);
        return;
      }
      this.pointerDot.classList.add('is-pressing');
      const small = this.isOverSelectableText(e.target) || this.isOverInteractive(e.target);
      if (this.worker) {
        this.worker.postMessage({ type: 'pointer_move', x: e.clientX, y: e.clientY, overText: small });
        this.worker.postMessage({ type: 'pointer_button', button: e.button, down: true });
      } else {
        this.engine?.pointer_move(e.clientX, e.clientY, small);
        this.engine?.pointer_button(e.button, true);
      }
    });

    window.addEventListener('pointerup', (e: PointerEvent) => {
      if (this.pgDragging) {
        this.pgDragging = false;
        forwardArenaPointer(e, false, false);
      }
      if (e.pointerType === 'touch') return;
      this.pointerDot.classList.remove('is-pressing');
      if (this.worker) this.worker.postMessage({ type: 'pointer_button', button: e.button, down: false });
      else this.engine?.pointer_button(e.button, false);
    });

    document.addEventListener('pointerleave', () => {
      document.body.classList.remove('pointer-visible');
    });

    window.addEventListener('resize', () => {
      const dpr = Math.min(2.0, Math.max(1, window.devicePixelRatio || 1));
      if (this.worker) {
        this.fx?.resize(window.innerWidth, window.innerHeight, dpr);
        this.worker.postMessage({ type: 'resize', cssW: window.innerWidth, cssH: window.innerHeight, dpr });
      } else {
        this.resizeCanvas();
        const eff = Math.min(2.0, Math.max(0.55, this.mainBaseDpr * this.resScale));
        this.engine?.resize(window.innerWidth, window.innerHeight, eff);
      }
      this.updateShowcaseFromScroll();
    });

    window.addEventListener(
      'scroll',
      () => {
        if (window.scrollY !== this.lastScrollY) {
          this.lastScrollY = window.scrollY;
          this.lastScrollChangeMs = performance.now();
        }
        this.updateShowcaseFromScroll();
      },
      { passive: true },
    );

    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        if (this.worker) {
          this.worker.postMessage({ type: 'set_paused', paused: true });
        }
        if (this.rafId !== null) {
          cancelAnimationFrame(this.rafId);
          this.rafId = null;
        }
        if (this.fxRafId !== null) {
          cancelAnimationFrame(this.fxRafId);
          this.fxRafId = null;
        }
      } else {
        if (this.worker) {
          this.worker.postMessage({ type: 'set_paused', paused: false });
          this.ensureFxLoop();
        } else if (this.engine && this.rafId === null) {
          this.lastFrameMs = performance.now();
          this.ensureMainLoop();
        }
      }
    });

    const onReducedChange = (e: MediaQueryListEvent) => {
      this.reducedMotion = e.matches;
      if (this.worker) this.worker.postMessage({ type: 'set_reduced_motion', reduced: this.reducedMotion });
      else this.engine?.set_reduced_motion(this.reducedMotion);
      this.applyReducedMotionState();
      this.updateShowcaseFromScroll();
    };
    this.reducedMotionQuery.addEventListener('change', onReducedChange);

    window.addEventListener(
      'wheel',
      (e: WheelEvent) => {
        if (this.worker) this.worker.postMessage({ type: 'wheel', deltaY: e.deltaY });
        else this.engine?.wheel(e.deltaY);
      },
      { passive: true },
    );
  }

  private isOverSelectableText(target: EventTarget | null): boolean {
    if (!(target instanceof Element)) return false;
    return Boolean(target.closest('p, h1, h2, h3, li, input, textarea'));
  }

  private isOverInteractive(target: EventTarget | null): boolean {
    if (!(target instanceof Element)) return false;
    return Boolean(target.closest('a, button, summary, input, [role="switch"], [role="tab"]'));
  }

  private applyCursorClass(): void {
    const active = this.cursorEnabled && !this.webglFailed && !this.isCoarsePointer;
    document.body.classList.toggle('pet-cursor-active', active);
    this.cursorToggle.setAttribute('aria-checked', String(this.cursorEnabled && !this.webglFailed));
  }

  private applyReducedMotionState(): void {
    document.body.classList.toggle('reduced-motion', this.reducedMotion);
    this.updateNotices();
  }

  private updateNotices(): void {
    const t = COPY[this.lang];
    if (this.webglFailed) {
      this.modeNotice.textContent = t.fallbackNotice;
      this.modeNotice.hidden = false;
    } else if (this.reducedMotion) {
      this.modeNotice.textContent = t.reducedNotice;
      this.modeNotice.hidden = false;
    } else if (this.isCoarsePointer && this.cursorEnabled) {
      this.modeNotice.textContent = t.touchHint;
      this.modeNotice.hidden = false;
    } else {
      this.modeNotice.hidden = true;
    }
  }

  private applyLanguage(): void {
    const t = COPY[this.lang];
    document.documentElement.lang = this.lang === 'zh' ? 'zh-CN' : 'en';
    document.documentElement.dataset.lang = this.lang;
    document.title = t.pageTitle;

    const setText = (id: string, text: string) => setTextIfChanged(document.getElementById(id), text);

    setText('skip-link', this.lang === 'zh' ? '跳到主要内容' : 'Skip to main content');
    setText('brand-text', t.brand);
    setText('nav-animals', t.navAnimals);
    setText('nav-outfits', t.navOutfits);
    setText('nav-actions', t.navActions);
    setText('nav-playground', t.navPlayground);
    setText('nav-details', t.navDetails);
    setText('header-download-text', t.headerDownload);
    document.getElementById('header-download-link')?.setAttribute('aria-label', t.headerDownloadLabel);
    setText('header-github-text', t.headerGithub);
    document.getElementById('header-github-link')?.setAttribute('aria-label', t.headerGithubLabel);

    setText('cursor-toggle-text', this.cursorEnabled && !this.webglFailed ? t.cursorOn : t.cursorOff);
    this.cursorToggle.setAttribute('aria-label', t.cursorLabel);
    setText('lang-toggle', t.langSwitch);

    setText('hero-eyebrow', t.heroEyebrow);
    setText('hero-line-1', t.heroLines[0]);
    setText('hero-line-2', t.heroLines[1]);
    setText('hero-line-3', t.heroLines[2]);
    setText('hero-lead', t.heroLead(this.counts));
    setText('download-btn-text', t.downloadCta);
    setText('download-note', t.downloadNote);
    setText('explore-btn-text', t.exploreBtn);
    setText('playground-jump-text', t.playgroundJumpBtn);

    setText('hop-btn-text', t.hopBtn);
    setText('track-snow', t.trackLabels.snow);
    setText('track-wet', t.trackLabels.wet);
    setText('track-mud', t.trackLabels.mud);

    // Playground static copy
    setText('pg-eyebrow', t.playground.eyebrow);
    setText('pg-title', t.playground.title);
    setText('pg-lead', t.playground.lead(this.counts));
    setText('pg-sync-text', t.playground.syncBadge);
    setText('pg-arena-hint', this.webglFailed ? t.playground.arenaFallbackHint : t.playground.arenaHint);
    const deckFallback = document.getElementById('pg-deck-fallback');
    if (deckFallback) {
      deckFallback.textContent = t.playground.deckFallbackHint;
      deckFallback.hidden = !this.webglFailed;
    }
    setText('pg-feed-btn', t.playground.feedBtn);
    setText('pg-ball-btn', this.pgState.ball.present ? t.playground.stowBallBtn : t.playground.tossBallBtn);
    setText('pg-random-btn', t.playground.randomBtn);
    setText('pg-clear-btn', t.playground.clearOutfitBtn);
    setText('pg-moves-label', t.playground.quickMovesLabel);
    setText('tab-animals', t.playground.tabAnimals);
    setText('tab-wardrobe', t.playground.tabWardrobe);
    setText('tab-coat', t.playground.tabCoat);
    setText('pg-wardrobe-hint', t.playground.emptySlotHint);

    // Ending sections (Features, Privacy, System Requirements, Download, FAQ)
    setText('features-eyebrow', t.ending.featuresEyebrow);
    setText('features-title', t.ending.featuresTitle);
    const featureGrid = document.getElementById('feature-grid');
    if (featureGrid) {
      featureGrid.innerHTML = t.ending
        .features(this.counts)
        .map(
          (f) => `
          <article class="info-card">
            <span class="card-tag">${f.tag}</span>
            <h3 class="card-title">${f.title}</h3>
            <p class="card-body">${f.body}</p>
          </article>`,
        )
        .join('');
    }

    setText('privacy-eyebrow', t.ending.privacyEyebrow);
    setText('privacy-title', t.ending.privacyTitle);
    const privacyGrid = document.getElementById('privacy-grid');
    if (privacyGrid) {
      privacyGrid.innerHTML = t.ending.privacyCards
        .map(
          (p, i) => `
          <article class="privacy-card">
            <span class="card-num">0${i + 1}</span>
            <h3 class="card-title">${p.title}</h3>
            <p class="card-body">${p.body}</p>
          </article>`,
        )
        .join('');
    }

    setText('sys-eyebrow', t.ending.sysEyebrow);
    setText('sys-title', t.ending.sysTitle);
    const sysList = document.getElementById('sys-list');
    if (sysList) {
      sysList.innerHTML = t.ending.sysList.map((item) => `<li>${item}</li>`).join('');
    }
    setText('download-card-title', t.ending.downloadCardTitle);
    setText('download-card-body', t.ending.downloadCardBody);
    setText('ending-download-btn-text', t.downloadCta);
    setText('ending-repo-link', t.footerRepoLink);

    setText('faq-eyebrow', t.ending.faqEyebrow);
    setText('faq-title', t.ending.faqTitle);
    const faqList = document.getElementById('faq-list');
    if (faqList) {
      faqList.innerHTML = t.ending
        .faq(this.counts)
        .map(
          (item, i) => `
          <details class="faq-item"${i === 0 ? ' open' : ''}>
            <summary class="faq-q">${item.q}</summary>
            <p class="faq-a">${item.a}</p>
          </details>`,
        )
        .join('');
    }

    // Footer
    setText('footer-title', t.footerTitle);
    setText('footer-stats', t.footerStats(this.counts));
    setText('footer-privacy', t.footerPrivacy);
    setText('footer-notice-heading', t.footerNoticeHeading);
    setText('footer-notice-body', t.footerNoticeBody);
    setText('footer-license-heading', t.footerLicenseHeading);
    setText('footer-license-body', t.footerLicenseBody);
    setText('footer-audio-heading', t.footerAudioHeading);
    setText('footer-audio-body', t.footerAudioBody);
    setText('footer-fonts-heading', t.footerFontsHeading);
    setText('footer-fonts-body', t.footerFontsBody);
    setText('footer-repo-link', t.footerRepoLink);

    // Update current section pill labels
    this.stagePills.querySelectorAll<HTMLButtonElement>('.animal-pill').forEach((btn) => {
      const idx = Number(btn.dataset.index);
      const nameSpan = btn.querySelector('.pill-name');
      if (nameSpan && STAGE_BEATS[idx]) {
        nameSpan.textContent = STAGE_BEATS[idx][this.lang].name;
      }
    });

    this.lastUiStateKey = '';
    this.syncActiveBeatUi(this.activeIndex);
    this.updateNotices();
  }

  /**
   * Updates all beat-dependent DOM elements (eyebrow, counter, chips, blurb, pills, track switcher).
   * Returns `true` if any layout-affecting DOM node changed so the caller can immediately
   * recompute `.showcase-anchor` geometry (fixing the RHEA-1056 instant-jump offset bug!).
   */
  private syncActiveBeatUi(index: number): boolean {
    this.activeIndex = index;
    const beat = STAGE_BEATS[index] ?? STAGE_BEATS[0];
    this.activeSection = beat.section;
    const uiKey = `${this.lang}|${index}|${this.counts.characters}|${this.counts.outfits}|${this.counts.idleMoves}|${this.webglFailed ? 1 : 0}|${this.reducedMotion ? 1 : 0}`;
    if (uiKey === this.lastUiStateKey) {
      return false;
    }
    this.lastUiStateKey = uiKey;

    let layoutChanged = false;
    const loc = beat[this.lang];
    const t = COPY[this.lang];
    const range = SECTION_RANGES[beat.section];
    const posInSec = index - range.start + 1;
    const totalInSec = range.end - range.start + 1;

    if (setTextIfChanged(document.getElementById('showcase-eyebrow'), t.sectionEyebrows[beat.section])) {
      layoutChanged = true;
    }
    const counterText =
      beat.section === 'animals'
        ? t.sectionCounters.animals(posInSec, totalInSec, this.counts.characters)
        : beat.section === 'outfits'
          ? t.sectionCounters.outfits(posInSec, totalInSec, this.counts.outfits)
          : t.sectionCounters.actions(posInSec, totalInSec, this.counts.idleMoves);
    if (setTextIfChanged(document.getElementById('showcase-counter'), counterText)) {
      layoutChanged = true;
    }
    if (setTextIfChanged(document.getElementById('animal-species'), loc.chip1)) {
      layoutChanged = true;
    }
    if (setTextIfChanged(document.getElementById('animal-move'), loc.chip2)) {
      layoutChanged = true;
    }
    if (setTextIfChanged(document.getElementById('animal-blurb'), loc.blurb)) {
      layoutChanged = true;
    }
    const hintText = this.reducedMotion ? t.sectionHintReduced : t.sectionHints[beat.section];
    if (setTextIfChanged(document.getElementById('showcase-hint'), hintText)) {
      layoutChanged = true;
    }

    const showTracks = beat.section === 'actions';
    if (this.trackSwitcher.hidden !== !showTracks) {
      this.trackSwitcher.hidden = !showTracks;
      layoutChanged = true;
    }

    if (this.buildSectionPills(beat.section)) {
      layoutChanged = true;
    }

    this.stagePills.querySelectorAll<HTMLButtonElement>('.animal-pill').forEach((btn) => {
      const isCurrent = Number(btn.dataset.index) === index;
      const ariaVal = isCurrent ? 'true' : 'false';
      if (btn.getAttribute('aria-current') !== ariaVal) {
        btn.setAttribute('aria-current', ariaVal);
      }
      btn.classList.toggle('is-active', isCurrent);
    });

    if (this.webglFailed) {
      const nextSrc = fallbackUrl(beat.characterId);
      if (this.showcaseFallbackImg.src !== nextSrc) {
        this.showcaseFallbackImg.src = nextSrc;
      }
    }
    if (this.showcaseFallbackImg.alt !== loc.name) {
      this.showcaseFallbackImg.alt = loc.name;
    }

    return layoutChanged;
  }

  private computeStageLayout(): StageLayout {
    const vw = window.innerWidth || 1;
    const vh = window.innerHeight || 1;
    const scrollY = window.scrollY;
    const heroRect = this.heroAnchor.getBoundingClientRect();
    const showRect = this.showcaseAnchor.getBoundingClientRect();
    const stickyRect = this.showcaseSticky.getBoundingClientRect();
    const topBarBottom = this.topBar ? this.topBar.getBoundingClientRect().bottom + 4 : 0;

    const FEET_RATIO = 162 / 220;

    if (this.reducedMotion) {
      const trackRect = this.showcaseTrack.getBoundingClientRect();
      const inShowcase = trackRect.top <= vh * 0.45 && trackRect.bottom > vh * 0.12;
      const rect = inShowcase ? showRect : heroRect;
      return {
        visible: rect.bottom > -40 && rect.top < vh + 40,
        cx: rect.left + rect.width * 0.5,
        feetY: rect.top + rect.height * FEET_RATIO,
        scale: rect.width / 240,
        clipTop: rect.top < topBarBottom ? topBarBottom : 0,
        heroT: inShowcase ? 1 : 0,
      };
    }

    const heroHomeCx = heroRect.left + heroRect.width * 0.5;
    const heroHomeFeetY = heroRect.top + scrollY + heroRect.height * FEET_RATIO;
    const heroHomeScale = heroRect.width / 240;

    const showHomeCx = showRect.left + showRect.width * 0.5;
    const showHomeFeetY = showRect.top - stickyRect.top + showRect.height * FEET_RATIO;
    const showHomeScale = showRect.width / 240;

    const trackTop = Math.max(1, this.showcaseTrack.offsetTop);
    const scrollable = Math.max(1, this.showcaseTrack.offsetHeight - vh);
    const trackBottom = trackTop + scrollable;

    if (scrollY < trackTop) {
      const heroT = Math.max(0, Math.min(1, scrollY / trackTop));
      const s = smoothstep(heroT);
      const arc = Math.sin(heroT * Math.PI);
      const cx = lerp(heroHomeCx, showHomeCx, s) + arc * Math.min(68, vw * 0.048);
      const feetY = lerp(heroHomeFeetY, showHomeFeetY, s) - arc * Math.min(22, vh * 0.028);
      const scale = lerp(heroHomeScale, showHomeScale, s);
      return { visible: true, cx, feetY, scale, clipTop: 0, heroT };
    }

    if (scrollY <= trackBottom) {
      return {
        visible: true,
        cx: showHomeCx,
        feetY: showHomeFeetY,
        scale: showHomeScale,
        clipTop: 0,
        heroT: 1,
      };
    }

    const over = scrollY - trackBottom;
    const feetY = showHomeFeetY - over;
    const topEdge = feetY - showHomeScale * 162;
    const visible = feetY + showHomeScale * 65 > 0;
    const clipTop = topEdge < topBarBottom ? topBarBottom : 0;
    return {
      visible,
      cx: showHomeCx,
      feetY,
      scale: showHomeScale,
      clipTop,
      heroT: 1,
    };
  }

  private applyWipeGeometry(loIdx: number, hiIdx: number, r: number): void {
    const cx = this.currentStage.cx;
    const cy = this.currentStage.feetY;
    if (r <= 0.5 || loIdx === hiIdx) {
      this.backdropWipe.style.clipPath = `circle(0px at ${cx.toFixed(1)}px ${cy.toFixed(1)}px)`;
      this.showcaseTitleWipe.style.clipPath = 'circle(0px at 50% 50%)';
      this.showcaseTitle.style.maskImage = 'none';
      this.showcaseTitle.style.webkitMaskImage = 'none';
    } else {
      const wrapRect = this.showcaseStageWrap.getBoundingClientRect();
      const localX = cx - wrapRect.left;
      const localY = cy - wrapRect.top;
      this.backdropWipe.style.clipPath = `circle(${r.toFixed(1)}px at ${cx.toFixed(1)}px ${cy.toFixed(1)}px)`;
      this.showcaseTitleWipe.style.clipPath = `circle(${r.toFixed(1)}px at ${localX.toFixed(1)}px ${localY.toFixed(1)}px)`;
      const cutout = `radial-gradient(circle at ${localX.toFixed(1)}px ${localY.toFixed(1)}px, transparent ${r.toFixed(1)}px, #000 ${(r + 0.5).toFixed(1)}px)`;
      this.showcaseTitle.style.maskImage = cutout;
      this.showcaseTitle.style.webkitMaskImage = cutout;
    }
  }

  private applyWipeState(
    loIdx: number,
    hiIdx: number,
    wipeT: number,
    activeIdxOverride?: number,
  ): { r: number; swapReached: boolean; uiChanged: boolean } {
    const lo: StageBeat = STAGE_BEATS[loIdx] ?? STAGE_BEATS[0];
    const hi: StageBeat = STAGE_BEATS[hiIdx] ?? lo;

    const vw = window.innerWidth || 1;
    const vh = window.innerHeight || 1;
    const stage = this.currentStage;
    const cx = stage.cx;
    const cy = stage.feetY;
    const maxR = Math.hypot(Math.max(cx, vw - cx), Math.max(cy, vh - cy)) + 16;
    const radiusFrac = wipeT <= 0.001 ? 0 : wipeT >= 0.999 ? 1 : Math.pow(wipeT, 1.48);
    const r = radiusFrac * maxR;
    const titleCoverRadius = Math.min(vw, vh) * 0.28;
    const swapReached = loIdx !== hiIdx && r >= titleCoverRadius;
    const activeIdx = activeIdxOverride ?? (swapReached ? hiIdx : loIdx);
    const active: StageBeat = STAGE_BEATS[activeIdx] ?? lo;

    const topRect = this.showcaseTop.getBoundingClientRect();
    const distToTopEdge = Math.hypot(
      Math.max(cx - topRect.left, topRect.right - cx) * 0.72,
      Math.max(0, cy - (topRect.top + topRect.height * 0.5)),
    );
    const topTheme = r >= distToTopEdge && loIdx !== hiIdx ? hi : lo;
    const bottomTheme = swapReached ? hi : lo;

    const wipeKey = `${this.lang}|${loIdx}|${hiIdx}|${activeIdx}|${r.toFixed(1)}|${cx.toFixed(1)}|${cy.toFixed(1)}|${topTheme.bg}|${bottomTheme.ink}|${this.counts.characters}`;
    if (wipeKey === this.lastWipeStateKey) {
      return { r, swapReached, uiChanged: false };
    }
    this.lastWipeStateKey = wipeKey;

    const root = document.documentElement.style;
    root.setProperty('--stage-bg', lo.bg);
    root.setProperty('--stage-wipe-bg', hi.bg);
    root.setProperty('--stage-display', lo.display);
    root.setProperty('--stage-wipe-display', hi.display);

    setTextIfChanged(this.showcaseTitle, lo[this.lang].poster);
    setTextIfChanged(this.showcaseTitleWipe, hi[this.lang].poster);

    this.applyWipeGeometry(loIdx, hiIdx, r);

    this.showcaseTop.style.setProperty('--stage-ink', topTheme.ink);

    root.setProperty('--stage-ink', bottomTheme.ink);
    root.setProperty('--stage-ink-soft', bottomTheme.inkSoft);
    root.setProperty('--stage-pill-bg', active.pillBg);
    root.setProperty('--stage-pill-fg', active.pillFg);
    root.setProperty('--stage-shadow', active.shadow);
    root.setProperty('--stage-chip-bg', bottomTheme.darkBg ? 'rgba(255, 255, 255, 0.16)' : 'rgba(255, 255, 255, 0.34)');
    root.setProperty('--stage-chip-border', bottomTheme.darkBg ? 'rgba(255, 255, 255, 0.42)' : 'rgba(7, 32, 61, 0.28)');

    if (this.themeMeta.content !== topTheme.bg) {
      this.themeMeta.content = topTheme.bg;
    }
    const uiChanged = this.syncActiveBeatUi(activeIdx);
    return { r, swapReached, uiChanged };
  }

  private pushLayoutToEngine(): void {
    const r = this.pgArenaRect;
    const pgScale = Math.max(0.82, Math.min(1.55, Math.min(r.width / 340, r.height / 270)));
    if (this.worker) {
      this.worker.postMessage({
        type: 'layout',
        stageVisible: this.currentStage.visible,
        stageCx: this.currentStage.cx,
        stageFeetY: this.currentStage.feetY,
        stageScale: this.currentStage.scale,
        stageClipTop: this.currentStage.clipTop,
        pgVisible: r.visible,
        pgLeft: r.left,
        pgTop: r.top,
        pgWidth: r.width,
        pgHeight: r.height,
        pgScale,
        pgOwnsCursor: this.pgOwnsCursor,
        stageWalkActive: this.stageWalking,
        stageWalkPhase: this.lastStageWalkPhase,
        stagePatrol: this.lastStagePatrol,
        cursorFootprints: this.lastCursorFootprints,
      });
      return;
    }
    if (!this.engine) return;
    this.engine.set_stage_layout(
      this.currentStage.visible,
      this.currentStage.cx,
      this.currentStage.feetY,
      this.currentStage.scale,
      this.currentStage.clipTop,
    );
    this.engine.set_playground_layout(r.visible, r.left, r.top, r.width, r.height, pgScale);
    this.engine.set_playground_owns_cursor(this.pgOwnsCursor);
    this.engine.set_stage_walk(this.stageWalking, this.lastStageWalkPhase);
    this.engine.set_stage_patrol(this.lastStagePatrol);
    this.engine.set_cursor_footprints(this.lastCursorFootprints);
    this.ensureMainLoop();
  }

  private pushShowcaseToEngine(beat: StageBeat, yaw: number, hop: number, coatOverride?: CoatMap): void {
    if (!this.hasEngine()) return;
    const outfitJson = beat.outfit ? JSON.stringify(beat.outfit) : '';
    const coat = coatOverride ?? beat.coat;
    const coatJson = coat ? JSON.stringify(coat) : '';
    const idleMoveId = this.reducedMotion ? '' : beat.idleMove;
    if (this.worker) {
      this.worker.postMessage({
        type: 'showcase',
        characterId: beat.characterId,
        idleMoveId,
        transitionYaw: yaw,
        transitionHop: hop,
        baseHeading: beat.heading,
        outfitJson,
        coatJson,
      });
      return;
    }
    this.engine!.set_showcase_state(
      beat.characterId,
      idleMoveId,
      yaw,
      hop,
      beat.heading,
      outfitJson,
      coatJson,
    );
    this.checkMainExtrasCompile();
  }

  private updatePlaygroundLayout(): void {
    const vh = window.innerHeight || 1;
    const rect = this.pgArena.getBoundingClientRect();
    const visible = rect.bottom > 10 && rect.top < vh - 10 && rect.width > 40 && rect.height > 40;
    this.pgArenaRect = {
      visible,
      left: rect.left,
      top: rect.top,
      width: rect.width,
      height: rect.height,
    };

    // Lazily load build-time thumbnail atlas ONLY once user approaches Playground (zero first-paint impact)
    if (!this.pgThumbActivated && rect.top < vh * 1.45) {
      this.pgThumbActivated = true;
      this.queueVisibleThumbnails();
    }

    // Hand cursor pet ownership smoothly to Playground once Playground enters center of screen
    const secRect = this.pgSection.getBoundingClientRect();
    const inPlaygroundOrBelow = secRect.top <= vh * 0.62;
    if (inPlaygroundOrBelow !== this.pgOwnsCursor) {
      this.pgOwnsCursor = inPlaygroundOrBelow;
      if (inPlaygroundOrBelow && this.hasEngine()) {
        this.sendPgAction('owns_cursor', true);
      } else if (this.hasEngine()) {
        this.sendPgAction('owns_cursor', false);
      }
    }
  }

  private syncTopNav(): void {
    const vh = window.innerHeight || 1;
    const detailsEl = document.getElementById('details');
    const inDetails = detailsEl ? detailsEl.getBoundingClientRect().top <= vh * 0.45 : false;
    const activeNavKey = inDetails ? 'details' : this.pgOwnsCursor ? 'playground' : this.activeSection;
    document.querySelectorAll<HTMLElement>('#chapter-nav .nav-chip').forEach((el) => {
      const key = el.dataset.jump ?? (el.getAttribute('href') || '').replace(/^#/, '');
      el.classList.toggle('is-active', key === activeNavKey);
    });
  }

  private updateShowcaseFromScroll(): void {
    this.updatePlaygroundLayout();
    this.currentStage = this.computeStageLayout();

    if (this.reducedMotion) {
      const beat = STAGE_BEATS[this.activeIndex];
      const { uiChanged } = this.applyWipeState(this.activeIndex, this.activeIndex, 0, this.activeIndex);
      if (uiChanged) {
        this.currentStage = this.computeStageLayout();
      }
      this.stageWalking = false;
      this.lastStageWalkPhase = 0;
      this.lastStagePatrol = false;
      this.lastCursorFootprints = false;
      this.updateStaticStillPosition(this.currentStage, beat.characterId, 0);
      this.pushLayoutToEngine();
      this.pushShowcaseToEngine(beat, 0, 0, beat.coat);
      this.syncTopNav();
      return;
    }

    // Region A: Hero -> "01 橘猫" continuous walk
    if (this.currentStage.heroT < 0.999) {
      const hT = this.currentStage.heroT;
      const { uiChanged } = this.applyWipeState(0, 0, 0, 0);
      if (uiChanged) {
        this.currentStage = this.computeStageLayout();
      }
      const recentlyScrolled = performance.now() - this.lastScrollChangeMs < 260;
      const midWalk = hT > 0.015 && hT < 0.985 && recentlyScrolled;
      this.stageWalking = midWalk;
      if (midWalk) {
        if (this.scrollWalkTimer !== null) clearTimeout(this.scrollWalkTimer);
        this.scrollWalkTimer = window.setTimeout(() => {
          this.scrollWalkTimer = null;
          if (this.stageWalking) this.updateShowcaseFromScroll();
        }, 280);
      }
      this.lastStageWalkPhase = hT * 2.8;
      this.lastStagePatrol = false;
      this.lastCursorFootprints = false;
      const walkYaw = Math.sin(hT * Math.PI) * 0.42;
      const walkHop = Math.sin(hT * Math.PI) * 0.06;
      this.updateStaticStillPosition(this.currentStage, STAGE_BEATS[0].characterId, walkHop);
      this.pushLayoutToEngine();
      this.pushShowcaseToEngine(STAGE_BEATS[0], walkYaw, walkHop);
      this.syncTopNav();
      return;
    }

    this.stageWalking = false;
    this.lastStageWalkPhase = 0;

    const vh = window.innerHeight || 1;
    const trackRect = this.showcaseTrack.getBoundingClientRect();
    const scrollable = Math.max(1, this.showcaseTrack.offsetHeight - vh);
    const scrolledInTrack = Math.max(0, Math.min(scrollable, -trackRect.top));
    const progress = (scrolledInTrack / scrollable) * (STAGE_BEATS.length - 1);

    const lo = Math.min(STAGE_BEATS.length - 2, Math.max(0, Math.floor(progress)));
    const hi = Math.min(STAGE_BEATS.length - 1, lo + 1);
    const frac = Math.max(0, Math.min(1, progress - lo));

    const wipeT = smoothstep((frac - 0.18) / 0.64);
    const { r, swapReached, uiChanged } = this.applyWipeState(lo, hi, wipeT);

    // FIX FOR RHEA-1056 INSTANT-JUMP OFFSET BUG:
    // If changing the beat's blurb/chips/pills altered `.showcase-bottom` line height,
    // immediately re-measure `.showcase-anchor` and push exact coordinates in this same pass!
    if (uiChanged) {
      this.currentStage = this.computeStageLayout();
      this.applyWipeGeometry(lo, hi, r);
    }

    const activeIdx = swapReached ? hi : lo;
    const active = STAGE_BEATS[activeIdx];
    const loBeat = STAGE_BEATS[lo];
    const hiBeat = STAGE_BEATS[hi];

    // Transition animation:
    // - Different character: side-profile leap handoff
    // - Same character (Dress-Up / Actions): lively celebratory mini-hop + subtle turn!
    const sameChar = loBeat.characterId === hiBeat.characterId;
    let transitionYaw = 0;
    let hop = 0;
    if (!sameChar) {
      if (frac > 0.20 && !swapReached) {
        const u = Math.min(1, (frac - 0.20) / 0.30);
        const side = sideProfileHeading(loBeat.heading);
        transitionYaw = (side - loBeat.heading) * smoothstep(u);
        hop = Math.sin(u * Math.PI * 0.5);
      } else if (swapReached && frac < 0.80) {
        const v = Math.max(0, Math.min(1, (frac - 0.48) / 0.32));
        const side = sideProfileHeading(hiBeat.heading);
        transitionYaw = (side - hiBeat.heading) * (1 - smoothstep(v));
        hop = Math.cos(v * Math.PI * 0.5);
      }
    } else if (frac > 0.20 && frac < 0.80) {
      const mid = (frac - 0.20) / 0.60;
      const bell = Math.sin(mid * Math.PI);
      hop = bell * 0.42;
      transitionYaw = lerp(loBeat.heading, hiBeat.heading, smoothstep(mid)) - active.heading;
    }

    // Smooth continuous coat-color interpolation when scrolling into/out of Beat 11 (`dress-coat`)
    let coatOverride: CoatMap | undefined = active.coat;
    if (hiBeat.coatLerpFrom && hiBeat.coat) {
      coatOverride = lerpCoatMap(hiBeat.coatLerpFrom, hiBeat.coat, wipeT);
    }

    // Enable stage patrol walk + footprints in Actions chapter
    const inActions = active.section === 'actions' && this.currentStage.visible;
    const patrol = Boolean(active.patrol && inActions && hop <= 0.08);
    this.lastStagePatrol = patrol;
    this.lastCursorFootprints = inActions;
    if (!inActions) {
      this.fx?.clearStagePrints();
    }

    this.updateStaticStillPosition(this.currentStage, active.characterId, hop);
    this.pushLayoutToEngine();
    this.pushShowcaseToEngine(active, transitionYaw, hop, coatOverride);
    this.syncTopNav();
  }

  // ─── DATA-DRIVEN PLAYGROUND UI ────────────────────────────────────────────

  private characterLabel(c: CatalogCharacter): string {
    return this.lang === 'zh' ? c.zh_name : c.name;
  }

  private garmentLabel(g: CatalogGarment): string {
    if (this.lang === 'zh') return g.name;
    return GARMENT_NAME_EN[g.id] ?? g.name;
  }

  private setLabel(s: CatalogSet): string {
    if (this.lang === 'zh') return s.name;
    return SET_NAME_EN[s.id] ?? s.name;
  }

  private renderPlaygroundControls(): void {
    const cat = this.catalog;
    if (!cat) return;

    // 1. Quick idle moves bar (from cat-core IdleMove::SPECS)
    this.pgMovesList.innerHTML = '';
    for (const mv of cat.idle_moves) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'move-chip';
      btn.dataset.move = mv.id;
      btn.textContent = this.lang === 'zh' ? mv.name : (IDLE_MOVE_EN[mv.id] ?? mv.name);
      btn.addEventListener('click', () => {
        if (!this.hasEngine()) return;
        this.sendPgAction('owns_cursor', true);
        this.sendPgAction('try_idle_move', mv.id);
      });
      this.pgMovesList.appendChild(btn);
    }

    // 2. Category filter chips (only categories that have >= 1 character in catalog + "all")
    this.pgCategoryFilters.innerHTML = '';
    const activeCats = new Set(cat.characters.map((c) => c.category));
    const catList = [
      { key: 'all', name: CATEGORY_LABELS.all[this.lang] },
      ...cat.categories
        .filter((c) => activeCats.has(c.key))
        .map((c) => ({
          key: c.key,
          name: this.lang === 'zh' ? c.name : (CATEGORY_LABELS[c.key]?.en ?? c.name),
        })),
    ];
    if (!catList.some((c) => c.key === this.pgCategory)) {
      this.pgCategory = 'all';
    }
    for (const item of catList) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'filter-chip' + (item.key === this.pgCategory ? ' is-active' : '');
      btn.dataset.category = item.key;
      btn.textContent = item.name;
      btn.addEventListener('click', () => {
        this.pgCategory = item.key;
        this.renderAnimalGrid();
        this.pgCategoryFilters.querySelectorAll<HTMLButtonElement>('.filter-chip').forEach((b) => {
          b.classList.toggle('is-active', b.dataset.category === this.pgCategory);
        });
        this.queueVisibleThumbnails();
      });
      this.pgCategoryFilters.appendChild(btn);
    }
    this.renderAnimalGrid();

    // 3. Wardrobe slot filters (only slots present in curated outfits + "sets" when curated sets exist)
    this.pgSlotFilters.innerHTML = '';
    const activeSlots = new Set(cat.outfits.map((g) => g.slot));
    const slotKeys = [
      ...cat.slots.filter((s) => activeSlots.has(s)),
      ...(cat.sets.length > 0 ? ['sets'] : []),
    ];
    if (!slotKeys.includes(this.pgSlot) && slotKeys.length > 0) {
      this.pgSlot = slotKeys[0];
    }
    for (const key of slotKeys) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'filter-chip' + (key === this.pgSlot ? ' is-active' : '');
      btn.dataset.slot = key;
      btn.textContent = SLOT_LABELS[key]?.[this.lang] ?? key;
      btn.addEventListener('click', () => {
        this.pgSlot = key;
        this.pgGarmentColorIdx = 0;
        this.pgSlotFilters.querySelectorAll<HTMLButtonElement>('.filter-chip').forEach((b) => {
          b.classList.toggle('is-active', b.dataset.slot === this.pgSlot);
        });
        this.renderWardrobeGrid();
        this.renderGarmentColorEditor();
        this.queueVisibleThumbnails();
      });
      this.pgSlotFilters.appendChild(btn);
    }

    // Head sub-group filter chips (only show when curated head pieces span > 1 group)
    const headGroups = new Set(cat.outfits.filter((g) => g.slot === 'head').map((g) => g.group));
    this.pgHeadGroupFilters.innerHTML = '';
    if (headGroups.size > 1) {
      for (const gkey of ['all', 'hat', 'hood', 'theme']) {
        if (gkey !== 'all' && !headGroups.has(gkey)) continue;
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'sub-chip' + (gkey === this.pgHeadGroup ? ' is-active' : '');
        btn.dataset.group = gkey;
        btn.textContent = HEAD_GROUP_LABELS[gkey]?.[this.lang] ?? gkey;
        btn.addEventListener('click', () => {
          this.pgHeadGroup = gkey;
          this.pgHeadGroupFilters.querySelectorAll<HTMLButtonElement>('.sub-chip').forEach((b) => {
            b.classList.toggle('is-active', b.dataset.group === this.pgHeadGroup);
          });
          this.renderWardrobeGrid();
          this.queueVisibleThumbnails();
        });
        this.pgHeadGroupFilters.appendChild(btn);
      }
    } else {
      this.pgHeadGroup = 'all';
    }

    this.renderWardrobeGrid();
    this.renderGarmentColorEditor();
    this.renderCoatEditor();
    this.syncPlaygroundUiState();
    this.syncFallbackPlaygroundControls();
    if (this.pgThumbActivated) {
      this.queueVisibleThumbnails();
    }
  }

  private renderThumbBoxHtml(thumbKey: string, swatch?: string): string {
    const tint = swatch ? ` style="--thumb-tint: ${swatch}"` : '';
    const sprite = this.thumbSpriteStyle(thumbKey);
    const hasThumb = sprite ? ' has-thumb' : '';
    const loaded = sprite ? ' is-loaded' : '';
    return `<span class="thumb-box${hasThumb}"${tint}><span class="thumb-sprite${loaded}" data-thumb-key="${thumbKey}"${sprite ? ` style="${sprite}"` : ''}></span></span>`;
  }

  private thumbSpriteStyle(key: string): string {
    if (!this.thumbAtlasReady || !this.thumbAtlas || !this.thumbAtlasUrl) return '';
    const pos = this.thumbAtlas.entries[key];
    if (!pos) return '';
    const [col, row] = pos;
    const cols = Math.max(1, this.thumbAtlas.cols);
    const rows = Math.max(1, this.thumbAtlas.rows);
    const bx = cols > 1 ? (col / (cols - 1)) * 100 : 0;
    const by = rows > 1 ? (row / (rows - 1)) * 100 : 0;
    return `background-image:url('${this.thumbAtlasUrl}');background-size:${cols * 100}% ${rows * 100}%;background-position:${bx.toFixed(4)}% ${by.toFixed(4)}%;`;
  }

  private renderAnimalGrid(): void {
    const cat = this.catalog;
    if (!cat) return;
    this.pgAnimalGrid.innerHTML = '';
    const chars =
      this.pgCategory === 'all' ? cat.characters : cat.characters.filter((c) => c.category === this.pgCategory);

    for (const c of chars) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'thumb-card' + (this.pgState.character === c.id ? ' is-selected' : '');
      btn.dataset.charId = c.id;
      btn.setAttribute('aria-pressed', this.pgState.character === c.id ? 'true' : 'false');

      const thumbKey = `character:${c.id}:`;
      const swatch = c.color_slots[0]?.default ?? '#E2E8F0';
      btn.innerHTML = `
        ${this.renderThumbBoxHtml(thumbKey, swatch)}
        <span class="thumb-name">${this.characterLabel(c)}</span>
      `;
      btn.addEventListener('click', () => {
        if (!this.hasEngine()) return;
        this.sendPgAction('owns_cursor', true);
        this.pgCoatSlotIdx = 0;
        this.sendPgAction('set_character', c.id);
      });
      this.pgAnimalGrid.appendChild(btn);
    }

    const panel = this.pgAnimalGrid.parentElement;
    if (panel) {
      let note = panel.querySelector<HTMLParagraphElement>('.pg-more-note');
      if (!note) {
        note = document.createElement('p');
        note.className = 'wardrobe-hint pg-more-note';
        panel.appendChild(note);
      }
      note.textContent = COPY[this.lang].playground.moreInAppNote(this.counts);
    }
  }

  private renderWardrobeGrid(): void {
    const cat = this.catalog;
    if (!cat) return;
    this.pgHeadGroupFilters.hidden = this.pgSlot !== 'head' || this.pgHeadGroupFilters.childElementCount === 0;
    this.pgGarmentGrid.innerHTML = '';

    if (this.pgSlot === 'sets') {
      for (const s of cat.sets) {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'thumb-card';
        btn.dataset.setId = s.id;
        const thumbKey = `set:${s.id}:`;
        btn.innerHTML = `
          ${this.renderThumbBoxHtml(thumbKey)}
          <span class="thumb-name">${this.setLabel(s)}</span>
        `;
        btn.addEventListener('click', () => {
          if (!this.hasEngine()) return;
          this.sendPgAction('owns_cursor', true);
          this.sendPgAction('apply_set', s.id);
        });
        this.pgGarmentGrid.appendChild(btn);
      }
      return;
    }

    const items = cat.outfits.filter((g) => {
      if (g.slot !== this.pgSlot) return false;
      if (this.pgSlot === 'head' && this.pgHeadGroup !== 'all' && g.group !== this.pgHeadGroup) return false;
      return true;
    });
    const wornInSlot = this.pgState.outfit[this.pgSlot]?.item ?? null;

    for (const g of items) {
      const selected = wornInSlot === g.id;
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'thumb-card' + (selected ? ' is-selected' : '');
      btn.dataset.garmentId = g.id;
      btn.setAttribute('aria-pressed', selected ? 'true' : 'false');

      const thumbKey = `garment:${g.id}:${g.slot}`;
      const swatch = g.colors[0] ?? '#CBD5E1';
      btn.innerHTML = `
        ${this.renderThumbBoxHtml(thumbKey, swatch)}
        <span class="thumb-name">${this.garmentLabel(g)}</span>
      `;
      btn.addEventListener('click', () => {
        if (!this.hasEngine()) return;
        this.sendPgAction('owns_cursor', true);
        this.pgGarmentColorIdx = 0;
        this.sendPgAction('toggle_garment', g.slot, g.id);
      });
      this.pgGarmentGrid.appendChild(btn);
    }
  }

  private renderGarmentColorEditor(): void {
    const cat = this.catalog;
    const editor = this.pgGarmentColorEditor;
    if (!cat || this.pgSlot === 'sets') {
      editor.hidden = true;
      return;
    }
    const worn = this.pgState.outfit[this.pgSlot];
    const garment = worn ? cat.outfits.find((g) => g.id === worn.item) : null;
    if (!worn || !garment || garment.colors.length === 0) {
      editor.hidden = true;
      return;
    }
    editor.hidden = false;
    const t = COPY[this.lang].playground;
    const idx = Math.min(this.pgGarmentColorIdx, garment.colors.length - 1);
    const currentHex = (worn.colors && worn.colors[idx]) || garment.colors[idx];

    editor.innerHTML = '';
    const head = document.createElement('div');
    head.className = 'editor-row-head';
    head.innerHTML = `<span class="editor-label">${t.garmentColorTitle} · ${this.garmentLabel(garment)}</span>`;
    if (garment.colors.length > 1) {
      const partWrap = document.createElement('div');
      partWrap.className = 'part-pills';
      garment.colors.forEach((defCol, i) => {
        const col = (worn.colors && worn.colors[i]) || defCol;
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'part-pill' + (i === idx ? ' is-active' : '');
        b.innerHTML = `<span class="color-dot" style="background:${col}"></span>${i === 0 ? t.primaryColor : t.secondaryColor}`;
        b.addEventListener('click', () => {
          this.pgGarmentColorIdx = i;
          this.renderGarmentColorEditor();
        });
        partWrap.appendChild(b);
      });
      head.appendChild(partWrap);
    }
    editor.appendChild(head);

    const swatchRow = document.createElement('div');
    swatchRow.className = 'swatch-row';
    const applyHex = (hex: string) => {
      if (!this.hasEngine()) return;
      this.sendPgAction('owns_cursor', true);
      this.sendPgAction('set_garment_color', this.pgSlot, idx, hex);
    };
    for (const sw of GARMENT_SWATCHES) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'swatch-btn' + (sw.toUpperCase() === currentHex.toUpperCase() ? ' is-active' : '');
      b.style.background = sw;
      b.setAttribute('aria-label', sw);
      b.addEventListener('click', () => applyHex(sw));
      swatchRow.appendChild(b);
    }

    const customWrap = document.createElement('div');
    customWrap.className = 'hex-input-wrap';
    const picker = document.createElement('input');
    picker.type = 'color';
    picker.className = 'native-color';
    picker.value = currentHex;
    picker.setAttribute('aria-label', t.hexLabel);
    picker.addEventListener('input', () => applyHex(picker.value));

    const hexInput = document.createElement('input');
    hexInput.type = 'text';
    hexInput.className = 'hex-input';
    hexInput.value = currentHex.toUpperCase();
    hexInput.maxLength = 7;
    hexInput.setAttribute('aria-label', t.hexLabel);
    hexInput.addEventListener('change', () => {
      const parsed = normalizeHexInput(hexInput.value);
      if (parsed) applyHex(parsed);
      else hexInput.value = currentHex.toUpperCase();
    });

    customWrap.append(picker, hexInput);
    swatchRow.appendChild(customWrap);
    editor.appendChild(swatchRow);
  }

  private renderCoatEditor(): void {
    const cat = this.catalog;
    const host = this.pgCoatEditor;
    if (!cat) return;
    const t = COPY[this.lang].playground;
    const activeChar = cat.characters.find((c) => c.id === this.pgState.character) ?? cat.characters[0];
    host.innerHTML = '';

    if (!activeChar || activeChar.color_slots.length === 0) {
      host.innerHTML = `<p class="deck-hint">${t.coatUnsupported}</p>`;
      return;
    }

    const activeIdx = Math.min(this.pgCoatSlotIdx, activeChar.color_slots.length - 1);
    const activeSlot = activeChar.color_slots[activeIdx];
    const currentHex = (this.pgState.coat[activeSlot.key] ?? activeSlot.default).toUpperCase();

    const slotBar = document.createElement('div');
    slotBar.className = 'coat-slot-bar';
    activeChar.color_slots.forEach((slot, i) => {
      const col = (this.pgState.coat[slot.key] ?? slot.default).toUpperCase();
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'part-pill' + (i === activeIdx ? ' is-active' : '');
      const label = this.lang === 'zh' ? slot.label : (COLOR_SLOT_LABEL_EN[slot.label] ?? COLOR_SLOT_EN[slot.key] ?? slot.label);
      b.innerHTML = `<span class="color-dot" style="background:${col}"></span>${label}`;
      b.addEventListener('click', () => {
        this.pgCoatSlotIdx = i;
        this.renderCoatEditor();
      });
      slotBar.appendChild(b);
    });

    const resetBtn = document.createElement('button');
    resetBtn.type = 'button';
    resetBtn.className = 'coat-reset-btn';
    resetBtn.textContent = t.coatResetBtn;
    resetBtn.disabled = Object.keys(this.pgState.coat).length === 0;
    resetBtn.addEventListener('click', () => {
      if (!this.hasEngine()) return;
      this.sendPgAction('owns_cursor', true);
      this.sendPgAction('reset_coat');
    });
    slotBar.appendChild(resetBtn);
    host.appendChild(slotBar);

    const swatches = activeSlot.key === 'inner' || activeSlot.key === 'nose' ? DETAIL_SWATCHES : COAT_SWATCHES;
    const swatchRow = document.createElement('div');
    swatchRow.className = 'swatch-row';

    const applyCoat = (hex: string) => {
      if (!this.hasEngine()) return;
      this.sendPgAction('owns_cursor', true);
      this.sendPgAction('set_coat_color', activeSlot.key, hex);
    };

    for (const sw of swatches) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'swatch-btn' + (sw.toUpperCase() === currentHex ? ' is-active' : '');
      b.style.background = sw;
      b.setAttribute('aria-label', sw);
      b.addEventListener('click', () => applyCoat(sw));
      swatchRow.appendChild(b);
    }

    const customWrap = document.createElement('div');
    customWrap.className = 'hex-input-wrap';
    const picker = document.createElement('input');
    picker.type = 'color';
    picker.className = 'native-color';
    picker.value = currentHex;
    picker.setAttribute('aria-label', t.hexLabel);
    picker.addEventListener('input', () => applyCoat(picker.value));

    const hexInput = document.createElement('input');
    hexInput.type = 'text';
    hexInput.className = 'hex-input';
    hexInput.value = currentHex;
    hexInput.maxLength = 7;
    hexInput.setAttribute('aria-label', t.hexLabel);
    hexInput.addEventListener('change', () => {
      const parsed = normalizeHexInput(hexInput.value);
      if (parsed) applyCoat(parsed);
      else hexInput.value = currentHex;
    });

    customWrap.append(picker, hexInput);
    swatchRow.appendChild(customWrap);
    host.appendChild(swatchRow);
  }

  private syncPlaygroundUiState(): void {
    const t = COPY[this.lang].playground;
    const c = this.catalog?.characters.find((x) => x.id === this.pgState.character);
    if (c) {
      setTextIfChanged(this.pgActivePetName, this.characterLabel(c));
    }
    this.pgBallBtn.textContent = this.pgState.ball.present ? t.stowBallBtn : t.tossBallBtn;
    this.pgBallBtn.setAttribute('aria-pressed', this.pgState.ball.present ? 'true' : 'false');

    // Sync animal grid selection
    this.pgAnimalGrid.querySelectorAll<HTMLButtonElement>('.thumb-card').forEach((btn) => {
      const sel = btn.dataset.charId === this.pgState.character;
      btn.classList.toggle('is-selected', sel);
      btn.setAttribute('aria-pressed', sel ? 'true' : 'false');
    });

    // Sync garment grid selection
    const wornInSlot = this.pgState.outfit[this.pgSlot]?.item ?? null;
    this.pgGarmentGrid.querySelectorAll<HTMLButtonElement>('.thumb-card').forEach((btn) => {
      if (!btn.dataset.garmentId) return;
      const sel = btn.dataset.garmentId === wornInSlot;
      btn.classList.toggle('is-selected', sel);
      btn.setAttribute('aria-pressed', sel ? 'true' : 'false');
    });

    this.renderGarmentColorEditor();
    this.renderCoatEditor();

    if (this.webglFailed) {
      this.pgFallbackImg.src = fallbackUrl(this.pgState.character);
    }
  }

  private queueVisibleThumbnails(): void {
    if (this.thumbAtlasReady) {
      this.applyThumbSprites();
      return;
    }
    if (this.thumbAtlasLoading) return;
    this.thumbAtlasLoading = true;
    void this.loadThumbAtlas();
  }

  private async loadThumbAtlas(): Promise<void> {
    try {
      const inlineManifest = document.getElementById('deskpaw-thumbs-manifest')?.textContent?.trim();
      const inlineUri = document.getElementById('deskpaw-thumbs-uri')?.textContent?.trim();
      let manifest: ThumbAtlasManifest;
      let url: string;
      if (inlineManifest && inlineUri) {
        manifest = JSON.parse(inlineManifest) as ThumbAtlasManifest;
        url = inlineUri;
      } else {
        const resp = await fetch('./thumbs/manifest.json');
        if (!resp.ok) throw new Error(`thumbs manifest HTTP ${resp.status}`);
        manifest = (await resp.json()) as ThumbAtlasManifest;
        url = `./thumbs/${manifest.file}`;
      }

      // Preload the single compressed sprite sheet off the critical path before showing sprites
      await new Promise<void>((resolve, reject) => {
        const img = new Image();
        img.decoding = 'async';
        img.onload = () => resolve();
        img.onerror = () => reject(new Error('Failed to decode thumbnail atlas'));
        img.src = url;
      });

      this.thumbAtlas = manifest;
      this.thumbAtlasUrl = url;
      this.thumbAtlasReady = true;
      this.applyThumbSprites();
    } catch (err) {
      console.warn('Build-time thumbnail atlas unavailable:', err);
    } finally {
      this.thumbAtlasLoading = false;
    }
  }

  private applyThumbSprites(): void {
    if (!this.thumbAtlasReady || !this.thumbAtlas || !this.thumbAtlasUrl) return;
    document.querySelectorAll<HTMLElement>('.thumb-sprite[data-thumb-key]').forEach((el) => {
      const key = el.dataset.thumbKey!;
      const style = this.thumbSpriteStyle(key);
      if (style) {
        el.setAttribute('style', style);
        el.classList.add('is-loaded');
        el.parentElement?.classList.add('has-thumb');
      }
    });
  }

  // ─── MAIN-THREAD FALLBACK FRAME LOOP (WITH DYNAMIC DPR & IDLE PAUSE) ─────

  private resizeCanvas(): void {
    this.mainBaseDpr = Math.min(2.0, Math.max(1, window.devicePixelRatio || 1));
    const effectiveDpr = Math.min(2.0, Math.max(0.55, this.mainBaseDpr * this.resScale));
    const w = Math.max(1, Math.round(window.innerWidth * effectiveDpr));
    const h = Math.max(1, Math.round(window.innerHeight * effectiveDpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
    this.fx?.resize(window.innerWidth, window.innerHeight, this.mainBaseDpr);
  }

  private updateMainDynamicScale(intervalMs: number, now: number): void {
    const steps = [1.0, 0.85, 0.72, 0.6];
    if (intervalMs <= 0 || intervalMs > 2500) return;
    this.mainEmaIntervalMs = this.mainEmaIntervalMs * 0.82 + intervalMs * 0.18;
    if (this.mainEmaIntervalMs > 36) {
      this.mainSlowFrames += 1;
      this.mainFastFrames = 0;
      if (this.mainSlowFrames >= 8 && this.mainScaleIdx < steps.length - 1 && now - this.mainLastScaleChangeMs >= 1600) {
        this.mainScaleIdx += 1;
        this.resScale = steps[this.mainScaleIdx];
        this.mainSlowFrames = 0;
        this.mainLastScaleChangeMs = now;
        this.resizeCanvas();
        const eff = Math.min(2.0, Math.max(0.55, this.mainBaseDpr * this.resScale));
        this.engine?.resize(window.innerWidth, window.innerHeight, eff);
      }
    } else if (this.mainEmaIntervalMs < 20) {
      this.mainFastFrames += 1;
      this.mainSlowFrames = 0;
      if (this.mainFastFrames >= 50 && this.mainScaleIdx > 0 && now - this.mainLastScaleChangeMs >= 4000) {
        this.mainScaleIdx -= 1;
        this.resScale = steps[this.mainScaleIdx];
        this.mainFastFrames = 0;
        this.mainLastScaleChangeMs = now;
        this.resizeCanvas();
        const eff = Math.min(2.0, Math.max(0.55, this.mainBaseDpr * this.resScale));
        this.engine?.resize(window.innerWidth, window.innerHeight, eff);
      }
    } else {
      this.mainSlowFrames = Math.max(0, this.mainSlowFrames - 1);
      this.mainFastFrames = Math.max(0, this.mainFastFrames - 1);
    }
  }

  private anyPetVisible(): boolean {
    return this.currentStage.visible || this.pgArenaRect.visible || this.cursorEnabled;
  }

  private ensureMainLoop(): void {
    if (!this.engine || document.hidden) return;
    if (!this.anyPetVisible()) {
      if (!this.mainClearedIdle) {
        this.engine.clear_canvas();
        this.mainClearedIdle = true;
      }
      return;
    }
    this.mainClearedIdle = false;
    if (this.rafId === null) {
      this.scheduleNextFrame();
    }
  }

  private scheduleNextFrame(): void {
    this.lastFrameMs = performance.now();
    this.rafId = requestAnimationFrame(this.tick);
  }

  private tick = (now: number): void => {
    this.rafId = null;
    if (!this.engine || document.hidden) return;
    if (!this.anyPetVisible()) {
      if (!this.mainClearedIdle) {
        this.engine.clear_canvas();
        this.mainClearedIdle = true;
      }
      return;
    }

    const intervalMs = this.lastFrameMs > 0 ? now - this.lastFrameMs : 16.67;
    const dt = Math.min(0.05, Math.max(0.001, intervalMs / 1000));
    this.lastFrameMs = now;

    if (window.scrollY !== this.lastScrollY) {
      this.lastScrollY = window.scrollY;
      this.lastScrollChangeMs = now;
      this.updateShowcaseFromScroll();
    } else if (this.stageWalking && now - this.lastScrollChangeMs >= 260) {
      this.stageWalking = false;
      this.engine.set_stage_walk(false, this.currentStage.heroT * 2.8);
    }

    const frameStart = performance.now();
    const ok = this.engine.frame(dt);
    const frameDur = performance.now() - frameStart;
    this.frameTimes.push(frameDur);
    if (this.frameTimes.length > 240) this.frameTimes.shift();

    // Pull new paw footprints & live playground ball/food positions for 2D overlay
    if (this.fx) {
      const rawPrints = this.engine.take_footprints_json();
      if (rawPrints !== '[]') {
        const events = JSON.parse(rawPrints) as FootprintEvent[];
        this.fx.pushPrints(events);
      }
      let pgFx: PlaygroundFxState | null = null;
      if (this.pgArenaRect.visible) {
        const livePg = JSON.parse(this.engine.playground_state_json()) as PlaygroundState;
        this.pgState.ball = livePg.ball;
        this.pgState.food = livePg.food;
        this.pgState.pet = livePg.pet;
        pgFx = {
          visible: true,
          left: this.pgArenaRect.left,
          top: this.pgArenaRect.top,
          width: this.pgArenaRect.width,
          height: this.pgArenaRect.height,
          ball: livePg.ball,
          food: livePg.food,
        };
      }
      this.fx.stepAndDraw(dt, pgFx);
    }

    if (ok && this.timings.liveCatMs === null) {
      this.liveEngineReady = true;
      this.timings.liveCatMs = Math.round(performance.now());
      requestAnimationFrame(() => {
        document.body.classList.add('live-engine-ready');
      });
      this.renderDebugPanel();
    } else {
      this.updateMainDynamicScale(intervalMs, now);
      if (this.debugOverlayEnabled && this.frameTimes.length % 30 === 0) {
        this.renderDebugPanel();
      }
    }

    this.rafId = requestAnimationFrame(this.tick);
  };

  private createDebugPanel(): void {
    if (this.debugEl) return;
    const el = document.createElement('div');
    el.className = 'debug-panel';
    el.id = 'debug-timing-panel';
    document.body.appendChild(el);
    this.debugEl = el;
    this.renderDebugPanel();
  }

  private renderDebugPanel(): void {
    if (!this.debugEl) return;
    const fmt = (v: number | null) => (v === null ? '…' : `${v} ms`);
    const sorted = [...this.frameTimes].sort((a, b) => a - b);
    const avg =
      this.renderMode === 'worker'
        ? this.workerAvgFrameMs.toFixed(2)
        : sorted.length
          ? (sorted.reduce((a, b) => a + b, 0) / sorted.length).toFixed(2)
          : '…';
    const p95 =
      this.renderMode === 'worker'
        ? this.workerP95FrameMs.toFixed(2)
        : sorted.length
          ? sorted[Math.floor(sorted.length * 0.95)].toFixed(2)
          : '…';
    const zh = this.lang === 'zh';
    this.debugEl.innerHTML = [
      `<strong>${zh ? 'DeskPaw 启动分段计时 (?debug)' : 'DeskPaw Boot Timings (?debug)'}</strong>`,
      `${zh ? '渲染线程' : 'Render mode'}: ${this.renderMode} (${Math.round(this.resScale * 100)}%)`,
      `${zh ? '文字出现 (FCP)' : 'Text paint (FCP)'}: ${fmt(this.timings.textPaintMs)}`,
      `${zh ? '静态猫出现' : 'Static cat ready'}: ${fmt(this.timings.staticCatMs)}`,
      `${zh ? '引擎下载/解码' : 'WASM load/decode'}: ${fmt(this.timings.wasmLoadMs)}`,
      `${zh ? '基础着色器编译' : 'Base shader'}: ${fmt(this.timings.shaderCompileMs)}`,
      `${zh ? '扩展着色器编译' : 'Extras shader'}: ${this.extrasReady ? fmt(this.timings.extrasCompileMs) : 'NO'}`,
      `${zh ? '会动的猫出现' : 'Live cat ready'}: ${fmt(this.timings.liveCatMs)}`,
      `${zh ? '帧耗时 (均值/P95)' : 'Frame (avg/P95)'}: ${avg} / ${p95} ms`,
      `${zh ? '后端' : 'Backend'}: ${this.webglFailed ? 'Fallback PNG' : this.backendInfo || '…'}`,
    ].join('<br>');
  }

  private exposeDebug(): void {
    window.__DESKPAW_DEBUG__ = () => {
      const sorted = [...this.frameTimes].sort((a, b) => a - b);
      const avg =
        this.renderMode === 'worker'
          ? this.workerAvgFrameMs
          : sorted.length
            ? sorted.reduce((a, b) => a + b, 0) / sorted.length
            : 0;
      const p95 =
        this.renderMode === 'worker'
          ? this.workerP95FrameMs
          : sorted.length
            ? sorted[Math.floor(sorted.length * 0.95)]
            : 0;
      const anchorRect = this.showcaseAnchor.getBoundingClientRect();
      const engineDebug = this.worker
        ? this.workerDebug
        : this.engine
          ? JSON.parse(this.engine.debug_state_json())
          : null;
      return {
        lang: this.lang,
        renderMode: this.renderMode,
        resScale: this.resScale,
        backend: this.backendInfo,
        activeIndex: this.activeIndex,
        activeBeat: STAGE_BEATS[this.activeIndex]?.id,
        activeSection: this.activeSection,
        totalBeats: STAGE_BEATS.length,
        webglFailed: this.webglFailed,
        reducedMotion: this.reducedMotion,
        cursorEnabled: this.cursorEnabled,
        firstCharacterMs: this.timings.liveCatMs,
        extrasPipelineCreated: this.worker ? this.extrasReady : this.engine ? this.engine.extras_pipeline_created() : false,
        activePrintCount: this.fx?.activePrintCount ?? 0,
        thumbAtlasReady: this.thumbAtlasReady,
        thumbCacheSize: this.thumbAtlas ? Object.keys(this.thumbAtlas.entries).length : 0,
        timings: { ...this.timings },
        stageLayout: { ...this.currentStage },
        anchorExpectedFeetY: anchorRect.top + anchorRect.height * (162 / 220),
        frameCount: this.renderMode === 'worker' ? this.workerFrameCount : this.frameTimes.length,
        avgFrameMs: Number(avg.toFixed(2)),
        p95FrameMs: Number(p95.toFixed(2)),
        playgroundState: this.pgState,
        engine: engineDebug,
      };
    };
  }
}

const app = new LandingApp();
void app.start();
