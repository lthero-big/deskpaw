#!/usr/bin/env node
/**
 * Reproducible landing-page performance benchmark (works on Windows Chrome/Edge D3D11
 * and Linux Chrome/Chromium). Measures 3 cold-profile trials by default:
 *   - First live moving cat time
 *   - Base shader & extras shader compile times
 *   - Uniform scroll (Hero -> Ending) + Playground (all tabs & wardrobe slots):
 *     longest main-thread rAF frame gap, count of gaps > 100 ms, main-thread long tasks
 *   - Exact WebGL/WebGPU graphics backend string
 *
 * Usage:
 *   node site/scripts/bench-site.mjs [--runs 3] [--dist site/dist] [--gate] [--out report.json]
 */

import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const SITE_DIR = path.resolve(__dirname, '..');

const args = process.argv.slice(2);
const argVal = (flag, fallback) => {
  const i = args.indexOf(flag);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const RUNS = Math.max(1, Number(argVal('--runs', '3')) || 3);
const DIST_DIR = path.resolve(process.cwd(), argVal('--dist', path.join(SITE_DIR, 'dist')));
const OUT_JSON = argVal('--out', '');
const GATE_MODE = args.includes('--gate');
const IS_WIN = process.platform === 'win32';

function findBrowser() {
  if (process.env.CHROME_PATH && fs.existsSync(process.env.CHROME_PATH)) {
    return process.env.CHROME_PATH;
  }
  const candidates = IS_WIN
    ? [
        'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
        'C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe',
        'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
        'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe',
      ]
    : [
        '/usr/bin/google-chrome',
        '/usr/bin/chromium',
        '/usr/bin/chromium-browser',
        '/usr/bin/microsoft-edge',
      ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  throw new Error(`No Chrome/Edge browser found. Checked: ${candidates.join(', ')}`);
}

function startStaticServer() {
  const mime = {
    '.html': 'text/html; charset=utf-8',
    '.js': 'application/javascript; charset=utf-8',
    '.css': 'text/css; charset=utf-8',
    '.wasm': 'application/wasm',
    '.woff2': 'font/woff2',
    '.png': 'image/png',
    '.webp': 'image/webp',
    '.json': 'application/json; charset=utf-8',
    '.txt': 'text/plain; charset=utf-8',
  };
  return new Promise((resolve) => {
    const server = http.createServer((req, res) => {
      const clean = (req.url || '/').split('?')[0];
      const target = path.join(DIST_DIR, clean === '/' ? 'index.html' : clean);
      if (!target.startsWith(DIST_DIR) || !fs.existsSync(target) || fs.statSync(target).isDirectory()) {
        res.writeHead(404);
        res.end('Not found');
        return;
      }
      res.writeHead(200, { 'Content-Type': mime[path.extname(target)] || 'application/octet-stream' });
      fs.createReadStream(target).pipe(res);
    });
    server.listen(0, '127.0.0.1', () => {
      resolve({ server, url: `http://127.0.0.1:${server.address().port}/` });
    });
  });
}

class CDPClient {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve);
      this.ws.addEventListener('error', reject);
    });
    this.ws.addEventListener('message', (ev) => {
      const msg = JSON.parse(String(ev.data));
      if (msg.id) {
        const p = this.pending.get(msg.id);
        if (p) {
          this.pending.delete(msg.id);
          if (msg.error) p.reject(new Error(`${msg.error.message} (${msg.error.code})`));
          else p.resolve(msg.result);
        }
      } else if (msg.method) {
        const fns = this.listeners.get(msg.method);
        if (fns) fns.forEach((fn) => fn(msg.params));
      }
    });
  }
  on(method, fn) {
    if (!this.listeners.has(method)) this.listeners.set(method, []);
    this.listeners.get(method).push(fn);
  }
  send(method, params = {}) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async eval(expr) {
    const res = await this.send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
    if (res.exceptionDetails) {
      throw new Error(`Eval error: ${res.exceptionDetails.exception?.description || res.exceptionDetails.text}`);
    }
    return res.result?.value;
  }
  close() {
    this.ws.close();
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function launchBrowser(browserPath) {
  const userDir = fs.mkdtempSync(path.join(os.tmpdir(), 'deskpaw-bench-'));
  const flags = [
    '--headless=new',
    '--no-sandbox',
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-extensions',
    '--disable-background-networking',
    '--disable-dev-shm-usage',
    '--disable-gpu-sandbox',
    '--enable-webgl',
    '--ignore-gpu-blocklist',
    '--use-gl=angle',
    ...(IS_WIN
      ? ['--use-angle=d3d11']
      : ['--use-angle=swiftshader', '--enable-unsafe-swiftshader']),
    '--remote-debugging-port=0',
    `--user-data-dir=${userDir}`,
    '--window-size=1280,800',
    'about:blank',
  ];

  const proc = spawn(browserPath, flags, { stdio: ['ignore', 'pipe', 'pipe'] });
  const wsUrl = await new Promise((resolve, reject) => {
    let stderr = '';
    proc.stderr.on('data', (chunk) => {
      stderr += chunk.toString();
      const m = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (m) resolve(m[1]);
    });
    proc.on('exit', (code) => reject(new Error(`Browser exited (${code}): ${stderr}`)));
    setTimeout(() => reject(new Error(`Browser startup timeout: ${stderr}`)), 20000);
  });

  const base = wsUrl.replace(/^ws:/, 'http:').replace(/\/devtools\/browser\/.*$/, '');
  const targets = await (await fetch(`${base}/json/list`)).json();
  const pageTarget = targets.find((t) => t.type === 'page') || targets[0];
  const client = new CDPClient(pageTarget.webSocketDebuggerUrl);
  await client.ready;
  await client.send('Page.enable');
  await client.send('Runtime.enable');
  await client.send('Emulation.setDeviceMetricsOverride', {
    width: 1280,
    height: 800,
    deviceScaleFactor: 1,
    mobile: false,
  });
  return { proc, client, userDir };
}

async function runSingleTrial(browserPath, url, runIndex) {
  const { proc, client, userDir } = await launchBrowser(browserPath);
  const errors = [];
  const consoleLogs = [];
  client.on('Runtime.exceptionThrown', (p) => {
    errors.push(p.exceptionDetails?.exception?.description || p.exceptionDetails?.text || 'exception');
  });
  client.on('Runtime.consoleAPICalled', (p) => {
    const text = (p.args || []).map((a) => a.value ?? a.description ?? '').join(' ');
    if (text) consoleLogs.push(`[${p.type}] ${text}`);
  });

  try {
    // Inject main-thread LongTask & rAF frame-gap observer BEFORE page scripts execute.
    await client.send('Page.addScriptToEvaluateOnNewDocument', {
      source: `
        window.__BENCH__ = {
          tracking: false,
          lastRaf: 0,
          rafGaps: [],
          longTasksAll: [],
          longTasksPostBoot: [],
          startTracking() {
            this.tracking = true;
            this.lastRaf = performance.now();
            this.rafGaps = [];
            this.longTasksPostBoot = [];
          },
          stopTracking() {
            this.tracking = false;
          }
        };
        try {
          new PerformanceObserver((list) => {
            for (const e of list.getEntries()) {
              const rec = { start: Math.round(e.startTime), duration: Number(e.duration.toFixed(1)) };
              window.__BENCH__.longTasksAll.push(rec);
              if (window.__BENCH__.tracking) {
                window.__BENCH__.longTasksPostBoot.push(rec);
              }
            }
          }).observe({ type: 'longtask', buffered: true });
        } catch {}
        function benchRaf(now) {
          if (window.__BENCH__.tracking && window.__BENCH__.lastRaf > 0) {
            window.__BENCH__.rafGaps.push(now - window.__BENCH__.lastRaf);
          }
          window.__BENCH__.lastRaf = now;
          requestAnimationFrame(benchRaf);
        }
        requestAnimationFrame(benchRaf);
      `,
    });

    await client.send('Page.navigate', { url });

    // Wait for first live moving cat (allow up to 180s so even unoptimized software D3D11 baselines finish cleanly)
    const t0 = Date.now();
    let bootDbg = null;
    while (Date.now() - t0 < 180000) {
      bootDbg = await client.eval('window.__DESKPAW_DEBUG__ ? window.__DESKPAW_DEBUG__() : null');
      if (bootDbg && bootDbg.firstCharacterMs !== null && !bootDbg.webglFailed) break;
      if (bootDbg && bootDbg.webglFailed) {
        console.error('Console logs before WebGL fallback:', consoleLogs.join('\n'));
        throw new Error('WebGL failed to initialize in benchmark browser');
      }
      await sleep(80);
    }
    if (!bootDbg || bootDbg.firstCharacterMs === null) {
      const glProbe = await client.eval(`(() => {
        try {
          const c = document.createElement('canvas');
          const gl = c.getContext('webgl2') || c.getContext('webgl');
          if (!gl) return { ok: false, reason: 'no gl context' };
          const ext = gl.getExtension('WEBGL_debug_renderer_info');
          return {
            ok: true,
            renderer: ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER),
            vendor: ext ? gl.getParameter(ext.UNMASKED_VENDOR_WEBGL) : gl.getParameter(gl.VENDOR),
          };
        } catch (e) { return { ok: false, reason: String(e) }; }
      })()`);
      console.error('Timeout diagnostics:', JSON.stringify({ bootDbg, glProbe, errors, consoleLogs }, null, 2));
      throw new Error('Timed out waiting for first live cat');
    }

    // Brief settle then start post-boot frame-gap + longtask tracking
    await sleep(300);
    await client.eval('window.__BENCH__.startTracking()');

    // Uniform scroll from Hero -> Ending at steady 60-step cadence (~3.6s total)
    const maxY = await client.eval('Math.max(1, document.documentElement.scrollHeight - window.innerHeight)');
    const steps = 60;
    let sawExtrasBefore = bootDbg.extrasPipelineCreated;
    let extrasTriggeredAt = null;
    let extrasReadyAt = null;

    for (let i = 1; i <= steps; i++) {
      const y = Math.round((i / steps) * maxY);
      const mx = Math.round(780 + Math.sin(i * 0.35) * 180);
      const my = Math.round(280 + Math.cos(i * 0.25) * 90);
      await client.eval(`window.scrollTo({ top: ${y}, behavior: 'instant' })`);
      await client.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: mx, y: my });
      await sleep(55);
      if (!sawExtrasBefore && extrasReadyAt === null) {
        const d = await client.eval('window.__DESKPAW_DEBUG__()');
        if (d.activeIndex >= 9 && extrasTriggeredAt === null) extrasTriggeredAt = Date.now();
        if (d.extrasPipelineCreated) extrasReadyAt = Date.now();
      }
    }

    // Scroll to Playground and switch through ALL tabs + wardrobe slots!
    await client.eval(`document.getElementById('playground').scrollIntoView({ behavior: 'instant' })`);
    await sleep(350);

    // Tab 1: Animals -> click category filters (duck, cat, all) & pick duck
    for (const cat of ['duck', 'cat', 'dog', 'all']) {
      await client.eval(`document.querySelector('#pg-category-filters button[data-category="${cat}"]')?.click()`);
      await sleep(140);
    }
    await client.eval(`document.querySelector('#pg-animal-grid button[data-char-id="duck"]')?.click()`);
    await sleep(180);

    // Tab 2: Wardrobe -> switch through all curated slots + sets, wear wizard-cloak (tests extras pipeline)
    await client.eval(`document.getElementById('tab-wardrobe').click()`);
    await sleep(180);
    for (const slot of ['head', 'eyes', 'ears', 'neck', 'body', 'back', 'feet', 'sets']) {
      await client.eval(`document.querySelector('#pg-slot-filters button[data-slot="${slot}"]')?.click()`);
      await sleep(140);
    }
    await client.eval(`document.querySelector('#pg-slot-filters button[data-slot="back"]')?.click()`);
    await sleep(120);
    await client.eval(`document.querySelector('#pg-garment-grid button[data-garment-id="wizard-cloak"]')?.click()`);
    await sleep(200);

    // Tab 3: Coat color + random outfit + ball + feed
    await client.eval(`document.getElementById('tab-coat').click()`);
    await sleep(180);
    await client.eval(`document.getElementById('pg-random-btn')?.click()`);
    await sleep(180);
    await client.eval(`document.getElementById('pg-ball-btn')?.click()`);
    await sleep(180);
    await client.eval(`document.getElementById('pg-feed-btn')?.click()`);
    await sleep(450);

    // Wait briefly if extras shader is still compiling in background Compiler Worker so trial reports its exact compile time.
    const waitExtrasStart = Date.now();
    while (Date.now() - waitExtrasStart < 25000) {
      const d = await client.eval('window.__DESKPAW_DEBUG__()');
      if (d.extrasPipelineCreated) break;
      await sleep(100);
    }

    await client.eval('window.__BENCH__.stopTracking()');

    const finalDbg = await client.eval('window.__DESKPAW_DEBUG__()');
    const bench = await client.eval('window.__BENCH__');

    const gaps = bench.rafGaps || [];
    const maxFrameGapMs = gaps.length ? Number(Math.max(...gaps).toFixed(1)) : 0;
    const frameGapsOver100ms = gaps.filter((g) => g > 100).length;
    const postLongTasks = bench.longTasksPostBoot || [];
    const longTasksOver100ms = postLongTasks.filter((t) => t.duration > 100).length;
    const maxLongTaskMs = postLongTasks.length ? Math.max(...postLongTasks.map((t) => t.duration)) : 0;

    return {
      run: runIndex + 1,
      backend: finalDbg.engine?.backend || finalDbg.backend || 'unknown',
      renderMode: finalDbg.renderMode || 'main',
      firstLiveCatMs: finalDbg.timings?.liveCatMs ?? finalDbg.firstCharacterMs,
      baseShaderCompileMs: finalDbg.timings?.shaderCompileMs ?? finalDbg.engine?.shader_compile_ms ?? null,
      extrasShaderCompileMs:
        finalDbg.timings?.extrasCompileMs ??
        finalDbg.engine?.extras_compile_ms ??
        (extrasReadyAt && extrasTriggeredAt ? Math.max(0, extrasReadyAt - extrasTriggeredAt) : null),
      extrasPrecompileMs: finalDbg.timings?.extrasPrecompileMs ?? null,
      extrasCommitMs: finalDbg.timings?.extrasCommitMs ?? null,
      extrasReady: Boolean(finalDbg.extrasPipelineCreated),
      thumbAtlasReady: Boolean(finalDbg.thumbAtlasReady),
      thumbAtlasCount: finalDbg.thumbCacheSize ?? 0,
      maxFrameGapMs,
      frameGapsOver100ms,
      longTaskCount: postLongTasks.length,
      longTasksOver100ms,
      maxLongTaskMs,
      longTasksDetail: postLongTasks.slice(0, 12),
      avgEngineFrameMs: finalDbg.avgFrameMs,
      p95EngineFrameMs: finalDbg.p95FrameMs,
      finalResScale: finalDbg.resScale ?? 1,
      errors,
    };
  } finally {
    client.close();
    proc.kill('SIGTERM');
    await sleep(250);
    try {
      fs.rmSync(userDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
    } catch {
      // Ignore Windows temp lock
    }
  }
}

function median(nums) {
  const valid = nums.filter((n) => typeof n === 'number' && Number.isFinite(n)).sort((a, b) => a - b);
  if (!valid.length) return null;
  const mid = Math.floor(valid.length / 2);
  return valid.length % 2 ? valid[mid] : Number(((valid[mid - 1] + valid[mid]) / 2).toFixed(1));
}

async function main() {
  const browserPath = findBrowser();
  const { server, url } = await startStaticServer();
  console.log(`Browser: ${browserPath}`);
  console.log(`Platform: ${process.platform} (${os.arch()}), serving ${DIST_DIR}`);

  const trials = [];
  try {
    for (let i = 0; i < RUNS; i++) {
      console.log(`Running trial ${i + 1}/${RUNS}...`);
      const res = await runSingleTrial(browserPath, url, i);
      trials.push(res);
      console.log(
        `  Run ${res.run}: liveCat=${res.firstLiveCatMs}ms baseShader=${res.baseShaderCompileMs}ms ` +
          `extrasShader=${res.extrasShaderCompileMs}ms maxGap=${res.maxFrameGapMs}ms ` +
          `gaps>100ms=${res.frameGapsOver100ms} longTasks>100ms=${res.longTasksOver100ms} ` +
          `maxLongTask=${res.maxLongTaskMs}ms mode=${res.renderMode} backend="${res.backend}"`,
      );
    }
  } finally {
    server.close();
  }

  const summary = {
    platform: process.platform,
    browser: path.basename(browserPath),
    backend: trials[0]?.backend || 'unknown',
    renderMode: trials[0]?.renderMode || 'main',
    runs: RUNS,
    medianFirstLiveCatMs: median(trials.map((t) => t.firstLiveCatMs)),
    medianBaseShaderMs: median(trials.map((t) => t.baseShaderCompileMs)),
    medianExtrasShaderMs: median(trials.map((t) => t.extrasShaderCompileMs)),
    medianMaxFrameGapMs: median(trials.map((t) => t.maxFrameGapMs)),
    medianGapsOver100ms: median(trials.map((t) => t.frameGapsOver100ms)),
    medianLongTasksOver100ms: median(trials.map((t) => t.longTasksOver100ms)),
    medianMaxLongTaskMs: median(trials.map((t) => t.maxLongTaskMs)),
    totalErrors: trials.reduce((acc, t) => acc + t.errors.length, 0),
    trials,
  };

  console.log('\n=== DESKPAW SITE BENCHMARK SUMMARY ===');
  console.log(JSON.stringify(summary, null, 2));

  if (OUT_JSON) {
    fs.writeFileSync(path.resolve(process.cwd(), OUT_JSON), JSON.stringify(summary, null, 2), 'utf8');
  }

  if (GATE_MODE) {
    const failures = [];
    if (summary.totalErrors > 0) failures.push(`runtime errors: ${summary.totalErrors}`);
    if (trials.some((t) => !t.extrasReady)) failures.push('extras shader never became ready');
    if (trials.some((t) => !t.thumbAtlasReady || (t.thumbAtlasCount ?? 0) < 15)) {
      failures.push('build-time thumbnail atlas did not load');
    }
    // Generous regression guard: fail only on clear main-thread stalls (>250ms median long task)
    // or extreme base shader compile regression (>15s on software D3D11).
    if ((summary.medianMaxLongTaskMs ?? 0) > 250) {
      failures.push(`median main-thread maxLongTaskMs=${summary.medianMaxLongTaskMs}ms > 250ms`);
    }
    if ((summary.medianBaseShaderMs ?? 0) > 15000) {
      failures.push(`median base shader compile=${summary.medianBaseShaderMs}ms > 15000ms`);
    }
    if (failures.length > 0) {
      console.error('BENCHMARK GATE FAILED:', failures.join('; '));
      process.exit(1);
    }
    console.log('BENCHMARK GATE PASSED.');
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
