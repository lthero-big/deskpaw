#!/usr/bin/env node
/**
 * Builds the DeskPaw landing page into `site/dist/` (for GitHub Pages later)
 * and optionally writes a zero-dependency double-click single-file HTML preview
 * (`--single-file <output.html>`) with WASM, fonts, and fallback PNGs embedded.
 */

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import zlib from 'node:zlib';
import * as esbuild from 'esbuild';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const SITE_DIR = path.resolve(__dirname, '..');
const WASM_DIR = path.join(SITE_DIR, 'wasm');
const PKG_DIR = path.join(SITE_DIR, 'src', 'pkg');
const DIST_DIR = path.join(SITE_DIR, 'dist');
const PUBLIC_DIR = path.join(SITE_DIR, 'public');

const args = process.argv.slice(2);
const skipWasm = args.includes('--skip-wasm');
const skipThumbs = args.includes('--skip-thumbs');
const serveMode = args.includes('--serve');
const singleFileIdx = args.indexOf('--single-file');
const singleFileOut = singleFileIdx >= 0 ? path.resolve(process.cwd(), args[singleFileIdx + 1]) : null;
const THUMBS_PKG_DIR = path.join(PKG_DIR, 'thumbs');
const DEMO_MANIFEST = path.join(SITE_DIR, 'demo-manifest.json');
const OG_CARD_PKG = path.join(PKG_DIR, 'og-card.png');
const RELEASE_TS = path.join(SITE_DIR, 'src', 'release.ts');

function loadDemoManifest() {
  return JSON.parse(fs.readFileSync(DEMO_MANIFEST, 'utf8'));
}

function loadReleaseTag() {
  const src = fs.readFileSync(RELEASE_TS, 'utf8');
  const match = src.match(/export const RELEASE_VERSION = '(\d+\.\d+\.\d+)';/);
  if (!match) {
    throw new Error(`Could not find RELEASE_VERSION in ${RELEASE_TS}`);
  }
  return `v${match[1]}`;
}

function findTool(name, versionFlag = '--version') {
  const candidates = [
    path.join(process.env.HOME || '', '.local', 'bin', name),
    path.join(process.env.HOME || '', '.cargo', 'bin', name),
    name,
  ];
  for (const c of candidates) {
    try {
      execFileSync(c, [versionFlag], { stdio: 'ignore' });
      return c;
    } catch {
      // try next
    }
  }
  return null;
}

function buildWasm() {
  console.log('[1/3] Building deskpaw-web (wasm32-unknown-unknown --release)...');
  const repoRoot = path.resolve(SITE_DIR, '..');
  const remapFlags = [];
  if (process.env.HOME) {
    remapFlags.push(`--remap-path-prefix=${process.env.HOME}=~`);
  }
  // Put more-specific repoRoot LAST because rustc applies the last matching remap prefix.
  remapFlags.push(`--remap-path-prefix=${repoRoot}=deskpaw`);
  const rustflags = [process.env.RUSTFLAGS || '', ...remapFlags].filter(Boolean).join(' ');
  execFileSync(
    'cargo',
    ['build', '--manifest-path', path.join(WASM_DIR, 'Cargo.toml'), '--target', 'wasm32-unknown-unknown', '--release', '--locked'],
    { stdio: 'inherit', env: { ...process.env, RUSTFLAGS: rustflags } },
  );

  const wasmBindgen = findTool('wasm-bindgen');
  if (!wasmBindgen) {
    throw new Error('wasm-bindgen CLI not found in PATH or ~/.local/bin');
  }
  fs.mkdirSync(PKG_DIR, { recursive: true });
  const rawWasm = path.join(WASM_DIR, 'target', 'wasm32-unknown-unknown', 'release', 'deskpaw_web.wasm');
  execFileSync(wasmBindgen, ['--target', 'web', '--out-dir', PKG_DIR, rawWasm], {
    stdio: 'inherit',
  });

  const wasmOut = path.join(PKG_DIR, 'deskpaw_web_bg.wasm');
  const wasmOpt = findTool('wasm-opt');
  if (wasmOpt) {
    console.log('      Optimizing WASM with wasm-opt -Oz...');
    execFileSync(
      wasmOpt,
      [
        '-Oz',
        '--strip-debug',
        '--enable-bulk-memory',
        '--enable-nontrapping-float-to-int',
        '--enable-sign-ext',
        '--enable-mutable-globals',
        '-o',
        wasmOut,
        wasmOut,
      ],
      { stdio: 'inherit' },
    );
  }
}

function copyDir(src, dst) {
  if (!fs.existsSync(src)) return;
  fs.mkdirSync(dst, { recursive: true });
  for (const entry of fs.readdirSync(src, { withFileTypes: true })) {
    const s = path.join(src, entry.name);
    const d = path.join(dst, entry.name);
    if (entry.isDirectory()) {
      copyDir(s, d);
    } else {
      fs.copyFileSync(s, d);
    }
  }
}

function buildThumbs() {
  const manifestPath = path.join(THUMBS_PKG_DIR, 'manifest.json');
  if (skipThumbs && fs.existsSync(manifestPath)) {
    console.log('[2/4] Skipping thumbnail atlas generation (--skip-thumbs).');
    return;
  }
  console.log('[2/4] Generating build-time thumbnail atlas via cat-render (web_thumbs)...');
  fs.rmSync(THUMBS_PKG_DIR, { recursive: true, force: true });
  fs.mkdirSync(THUMBS_PKG_DIR, { recursive: true });
  const repoRoot = path.resolve(SITE_DIR, '..');
  execFileSync(
    'cargo',
    [
      'run',
      '--release',
      '--locked',
      '-p',
      'cat-render',
      '--bin',
      'web_thumbs',
      '--',
      THUMBS_PKG_DIR,
      '96',
      '--manifest',
      DEMO_MANIFEST,
      '--og-card',
      OG_CARD_PKG,
    ],
    { stdio: 'inherit', cwd: repoRoot },
  );

  const pngPath = path.join(THUMBS_PKG_DIR, 'atlas.png');
  const webpPath = path.join(THUMBS_PKG_DIR, 'atlas.webp');
  let finalFile = 'atlas.png';
  const ffmpeg = findTool('ffmpeg', '-version');
  if (ffmpeg) {
    try {
      execFileSync(
        ffmpeg,
        ['-y', '-loglevel', 'error', '-i', pngPath, '-c:v', 'libwebp', '-quality', '82', '-compression_level', '6', webpPath],
        { stdio: 'inherit' },
      );
      if (fs.existsSync(webpPath) && fs.statSync(webpPath).size < fs.statSync(pngPath).size) {
        finalFile = 'atlas.webp';
        fs.unlinkSync(pngPath);
      }
    } catch {
      // Keep PNG fallback if libwebp encoder is unavailable.
    }
  }

  const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  manifest.file = finalFile;
  fs.writeFileSync(manifestPath, JSON.stringify(manifest), 'utf8');
  const imgBytes = fs.statSync(path.join(THUMBS_PKG_DIR, finalFile)).size;
  const manBytes = fs.statSync(manifestPath).size;
  console.log(
    `      Thumbnail atlas ready: ${Object.keys(manifest.entries).length} entries, ${finalFile} ${(imgBytes / 1024).toFixed(1)} KB + manifest ${(manBytes / 1024).toFixed(1)} KB`,
  );
}

async function generateCatalogCounts() {
  const pkgJs = path.join(PKG_DIR, 'deskpaw_web.js');
  const pkgWasm = path.join(PKG_DIR, 'deskpaw_web_bg.wasm');
  const mod = await import(`${pathToFileURL(pkgJs).href}?t=${Date.now()}`);
  mod.initSync({ module: fs.readFileSync(pkgWasm) });
  const raw = JSON.parse(mod.catalog_json());
  const counts = {
    characters: Number(raw.character_count),
    outfits: Number(raw.outfit_count),
    sets: Number(raw.set_count ?? 0),
    idleMoves: Number(raw.idle_move_count),
    acts: Number(raw.act_count),
  };
  const outTs = [
    '// Auto-generated by site/scripts/build.mjs from cat-core (catalog_json). Do not edit.',
    `export const GENERATED_COUNTS = ${JSON.stringify(counts)} as const;`,
    '',
  ].join('\n');
  fs.writeFileSync(path.join(PKG_DIR, 'catalog-counts.ts'), outTs, 'utf8');
  console.log(
    `      Catalog counts from cat-core: ${counts.characters} characters, ${counts.outfits} outfits, ${counts.sets} sets, ${counts.idleMoves} idle moves, ${counts.acts} acts`,
  );
  return counts;
}

function renderIndexHtml(counts, releaseTag) {
  const html = fs
    .readFileSync(path.join(SITE_DIR, 'index.html'), 'utf8')
    .replaceAll('__DESKPAW_CHARACTER_COUNT__', String(counts.characters))
    .replaceAll('__DESKPAW_OUTFIT_COUNT__', String(counts.outfits))
    .replaceAll('__DESKPAW_SET_COUNT__', String(counts.sets))
    .replaceAll('__DESKPAW_IDLE_MOVE_COUNT__', String(counts.idleMoves))
    .replaceAll('__DESKPAW_ACT_COUNT__', String(counts.acts))
    .replaceAll('__DESKPAW_RELEASE_TAG__', releaseTag);
  const leftover = html.match(/__DESKPAW_[A-Z0-9_]+__/g);
  if (leftover) {
    throw new Error(`Unreplaced placeholder(s) in site/index.html: ${[...new Set(leftover)].join(', ')}`);
  }
  return html;
}

async function buildDist(counts, releaseTag) {
  console.log('[3/4] Bundling site + render worker into site/dist/...');
  fs.rmSync(DIST_DIR, { recursive: true, force: true });
  fs.mkdirSync(path.join(DIST_DIR, 'pkg'), { recursive: true });

  await esbuild.build({
    entryPoints: [path.join(SITE_DIR, 'src', 'main.ts')],
    bundle: true,
    format: 'esm',
    target: 'es2022',
    minify: true,
    outfile: path.join(DIST_DIR, 'main.js'),
  });

  await esbuild.build({
    entryPoints: [path.join(SITE_DIR, 'src', 'render-worker.ts')],
    bundle: true,
    format: 'iife',
    target: 'es2020',
    minify: true,
    define: { 'import.meta.url': '"http://deskpaw.local/"' },
    outfile: path.join(DIST_DIR, 'render-worker.js'),
  });

  await esbuild.build({
    entryPoints: [path.join(SITE_DIR, 'src', 'style.css')],
    bundle: false,
    minify: true,
    outfile: path.join(DIST_DIR, 'style.css'),
  });

  fs.writeFileSync(path.join(DIST_DIR, 'index.html'), renderIndexHtml(counts, releaseTag), 'utf8');
  fs.copyFileSync(path.join(PKG_DIR, 'deskpaw_web_bg.wasm'), path.join(DIST_DIR, 'pkg', 'deskpaw_web_bg.wasm'));
  copyDir(path.join(PUBLIC_DIR, 'fonts'), path.join(DIST_DIR, 'fonts'));
  // Copy ONLY fallback PNGs belonging to curated demo characters (no unused animals!)
  const curatedIds = new Set(loadDemoManifest().characters || []);
  const srcFallbacks = path.join(PUBLIC_DIR, 'fallbacks');
  const dstFallbacks = path.join(DIST_DIR, 'fallbacks');
  if (fs.existsSync(srcFallbacks)) {
    fs.mkdirSync(dstFallbacks, { recursive: true });
    for (const file of fs.readdirSync(srcFallbacks)) {
      if (!file.endsWith('.png')) continue;
      const id = file.replace(/\.png$/, '');
      if (curatedIds.has(id)) {
        fs.copyFileSync(path.join(srcFallbacks, file), path.join(dstFallbacks, file));
      }
    }
  }
  copyDir(THUMBS_PKG_DIR, path.join(DIST_DIR, 'thumbs'));
  if (fs.existsSync(OG_CARD_PKG)) {
    fs.copyFileSync(OG_CARD_PKG, path.join(DIST_DIR, 'og-card.png'));
  }

  reportSizes();
}

async function buildSingleFile(outPath, counts, releaseTag) {
  console.log(`[4/4] Packing double-click single-file preview -> ${outPath}`);

  // Build classic IIFE bundle (works directly on file:// without module CORS restrictions!).
  const jsRes = await esbuild.build({
    entryPoints: [path.join(SITE_DIR, 'src', 'main.ts')],
    bundle: true,
    format: 'iife',
    target: 'es2020',
    minify: true,
    define: { 'import.meta.url': '"http://deskpaw.local/"' },
    write: false,
  });
  const jsCode = jsRes.outputFiles[0].text;

  // Build classic IIFE render worker so file:// preview can launch an OffscreenCanvas Blob Worker.
  const workerRes = await esbuild.build({
    entryPoints: [path.join(SITE_DIR, 'src', 'render-worker.ts')],
    bundle: true,
    format: 'iife',
    target: 'es2020',
    minify: true,
    define: { 'import.meta.url': '"http://deskpaw.local/"' },
    write: false,
  });
  const workerCodeSafe = workerRes.outputFiles[0].text.replaceAll('</script>', '<\\/script>');

  // Inline all self-hosted WOFF2 fonts as data URIs into minified CSS.
  const cssRes = await esbuild.build({
    entryPoints: [path.join(SITE_DIR, 'src', 'style.css')],
    bundle: false,
    minify: true,
    write: false,
  });
  let cssCode = cssRes.outputFiles[0].text;
  const fontsDir = path.join(PUBLIC_DIR, 'fonts');
  for (const file of fs.readdirSync(fontsDir)) {
    if (!file.endsWith('.woff2')) continue;
    const b64 = fs.readFileSync(path.join(fontsDir, file)).toString('base64');
    const dataUri = `data:font/woff2;base64,${b64}`;
    cssCode = cssCode.replaceAll(`./fonts/${file}`, dataUri);
  }

  // Inline ONLY curated character fallback PNGs as data URIs so offline/no-WebGL works on file:// too.
  const curatedIds = new Set(loadDemoManifest().characters || []);
  const fallbacksDir = path.join(PUBLIC_DIR, 'fallbacks');
  const fallbackMap = {};
  if (fs.existsSync(fallbacksDir)) {
    for (const file of fs.readdirSync(fallbacksDir)) {
      if (!file.endsWith('.png')) continue;
      const id = file.replace(/\.png$/, '');
      if (!curatedIds.has(id)) continue;
      fallbackMap[id] = `data:image/png;base64,${fs.readFileSync(path.join(fallbacksDir, file)).toString('base64')}`;
    }
  }

  // Inline build-time thumbnail atlas as lazy text/plain scripts (not decoded until user approaches Playground).
  const thumbsManifestPath = path.join(THUMBS_PKG_DIR, 'manifest.json');
  let thumbsScripts = [];
  let thumbsAddedBytes = 0;
  if (fs.existsSync(thumbsManifestPath)) {
    const manifestText = fs.readFileSync(thumbsManifestPath, 'utf8').trim();
    const manifest = JSON.parse(manifestText);
    const atlasPath = path.join(THUMBS_PKG_DIR, manifest.file);
    const atlasMime = manifest.file.endsWith('.webp') ? 'image/webp' : 'image/png';
    const atlasUri = `data:${atlasMime};base64,${fs.readFileSync(atlasPath).toString('base64')}`;
    const s1 = `<script type="application/json" id="deskpaw-thumbs-manifest">${manifestText}</script>`;
    const s2 = `<script type="text/plain" id="deskpaw-thumbs-uri">${atlasUri}</script>`;
    thumbsScripts = [s1, s2];
    thumbsAddedBytes = Buffer.byteLength(s1 + '\n' + s2, 'utf8');
  }

  const wasmB64 = fs.readFileSync(path.join(PKG_DIR, 'deskpaw_web_bg.wasm')).toString('base64');

  let html = renderIndexHtml(counts, releaseTag);
  html = html.replace('<link rel="stylesheet" href="./style.css" />', () => `<style>${cssCode}</style>`);
  for (const [id, uri] of Object.entries(fallbackMap)) {
    html = html.replaceAll(`./fallbacks/${id}.png`, uri);
  }

  const safeJsCode = jsCode.replaceAll('</script>', '<\\/script>');
  const inlineScripts = [
    `<script>window.__DESKPAW_FALLBACKS__=${JSON.stringify(fallbackMap)};</script>`,
    `<script type="text/plain" id="deskpaw-wasm-b64">${wasmB64}</script>`,
    `<script type="text/plain" id="deskpaw-worker-js">${workerCodeSafe}</script>`,
    ...thumbsScripts,
    `<script>${safeJsCode}</script>`,
  ].join('\n');
  html = html.replace('<script type="module" src="./main.js"></script>', () => inlineScripts);

  fs.mkdirSync(path.dirname(outPath), { recursive: true });
  fs.writeFileSync(outPath, html, 'utf8');
  const bytes = fs.statSync(outPath).size;
  console.log(
    `      Single-file HTML ready: ${(bytes / (1024 * 1024)).toFixed(2)} MB (thumbnail atlas adds ${(thumbsAddedBytes / 1024).toFixed(1)} KB) (${outPath})`,
  );
}

function reportSizes() {
  const walk = (dir) => {
    const out = [];
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) out.push(...walk(full));
      else out.push(full);
    }
    return out;
  };
  let totalRaw = 0;
  let totalGzip = 0;
  console.log('      Asset sizes in site/dist/:');
  for (const file of walk(DIST_DIR).sort()) {
    const rel = path.relative(DIST_DIR, file);
    if (rel.endsWith('.txt') || rel.endsWith('.md')) continue;
    const buf = fs.readFileSync(file);
    const gz = zlib.gzipSync(buf, { level: 9 }).length;
    totalRaw += buf.length;
    totalGzip += gz;
    console.log(`        ${rel.padEnd(36)} raw ${(buf.length / 1024).toFixed(1).padStart(7)} KB | gzip ${(gz / 1024).toFixed(1).padStart(7)} KB`);
  }
  console.log(`      TOTAL (excl. licenses): raw ${(totalRaw / 1024).toFixed(1)} KB | gzip ${(totalGzip / 1024).toFixed(1)} KB`);
}

function serveDist() {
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
  server.listen(4173, '127.0.0.1', () => {
    console.log('Preview running at http://127.0.0.1:4173/');
  });
}

async function main() {
  if (!skipWasm) {
    buildWasm();
  }
  buildThumbs();
  const counts = await generateCatalogCounts();
  const releaseTag = loadReleaseTag();
  await buildDist(counts, releaseTag);
  if (singleFileOut) {
    await buildSingleFile(singleFileOut, counts, releaseTag);
  }
  if (serveMode) {
    serveDist();
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
