#!/usr/bin/env node
/**
 * Checks that the published Windows release version defined in `site/src/release.ts`
 * stays consistent across the website sources (`site/index.html`, `site/src/data.ts`),
 * built site output (when present or `--check-dist` is passed), and `README.md` / `README.en.md`.
 *
 * Intentionally does NOT compare against `Cargo.toml` because version bumps on `main`
 * happen before a GitHub Release is published.
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const SITE_DIR = path.resolve(__dirname, '..');
const REPO_ROOT = path.resolve(SITE_DIR, '..');
const RELEASE_TS = path.join(SITE_DIR, 'src', 'release.ts');
const INDEX_HTML = path.join(SITE_DIR, 'index.html');
const DATA_TS = path.join(SITE_DIR, 'src', 'data.ts');
const DIST_INDEX_HTML = path.join(SITE_DIR, 'dist', 'index.html');
const DIST_MAIN_JS = path.join(SITE_DIR, 'dist', 'main.js');
const checkDistRequired = process.argv.includes('--check-dist');

const errors = [];

function fail(msg) {
  errors.push(msg);
}

function readUtf8(filePath) {
  return fs.readFileSync(filePath, 'utf8');
}

function loadReleaseVersion() {
  const src = readUtf8(RELEASE_TS);
  const m = src.match(/export const RELEASE_VERSION = '(\d+\.\d+\.\d+)';/);
  if (!m) {
    throw new Error(`Could not find RELEASE_VERSION in ${path.relative(REPO_ROOT, RELEASE_TS)}`);
  }
  return m[1];
}

function checkMatches(fileLabel, text, pattern, expected, description, minCount = 1) {
  const matches = [...text.matchAll(pattern)];
  if (matches.length < minCount) {
    fail(`${fileLabel}: expected at least ${minCount} ${description}, found ${matches.length}`);
    return;
  }
  for (const m of matches) {
    for (let i = 1; i < m.length; i++) {
      if (m[i] !== expected) {
        fail(`${fileLabel}: ${description} has "${m[i]}", expected "${expected}" (match: ${m[0]})`);
      }
    }
  }
}

function checkNoMatch(fileLabel, text, pattern, description) {
  const matches = [...text.matchAll(pattern)];
  for (const m of matches) {
    fail(`${fileLabel}: unexpected ${description}: "${m[0]}"`);
  }
}

const version = loadReleaseVersion();
const tag = `v${version}`;

// 1. Website HTML template (`site/index.html`)
const indexHtml = readUtf8(INDEX_HTML);
for (const id of [
  'download-btn-text',
  'download-note',
  'download-card-title',
  'download-card-body',
  'ending-download-btn-text',
]) {
  const elRe = new RegExp(`id="${id}"[^>]*>([\\s\\S]*?)</`, 'm');
  const m = indexHtml.match(elRe);
  if (!m) {
    fail(`site/index.html: missing element #${id}`);
  } else if (!m[1].includes('__DESKPAW_RELEASE_TAG__')) {
    fail(`site/index.html: #${id} must reference __DESKPAW_RELEASE_TAG__`);
  }
}
checkNoMatch(
  'site/index.html',
  indexHtml,
  /(?:下载 Windows (?:正式)?版|DeskPaw Windows)\s+v\d+\.\d+\.\d+|v\d+\.\d+\.\d+\s+正式版已发布/g,
  'hardcoded release version (use __DESKPAW_RELEASE_TAG__)',
);
for (const id of ['header-download-link', 'download-btn', 'ending-download-btn']) {
  const anchorRe = new RegExp(`<a[^>]*id="${id}"[^>]*>`, 'm');
  const m = indexHtml.match(anchorRe);
  if (!m || !m[0].includes('href="https://github.com/lthero-big/deskpaw/releases/latest"')) {
    fail(`site/index.html: #${id} must link to https://github.com/lthero-big/deskpaw/releases/latest`);
  }
}

// 2. Website copy (`site/src/data.ts`)
const dataTs = readUtf8(DATA_TS);
if (!dataTs.includes("from './release'")) {
  fail("site/src/data.ts: must import RELEASE_TAG from './release'");
}
const tagRefs = [...dataTs.matchAll(/\$\{RELEASE_TAG\}/g)].length;
if (tagRefs < 10) {
  fail(`site/src/data.ts: expected at least 10 \${RELEASE_TAG} references (ZH+EN), found ${tagRefs}`);
}
checkNoMatch(
  'site/src/data.ts',
  dataTs,
  /(?:下载 Windows (?:正式)?版|DeskPaw Windows|Download Windows|DeskPaw|Windows)\s+v\d+\.\d+\.\d+|v\d+\.\d+\.\d+\s+(?:正式版已发布|out now)/g,
  'hardcoded release version (use ${RELEASE_TAG})',
);

// 3. README.md & README.en.md
for (const readmeName of ['README.md', 'README.en.md']) {
  const text = readUtf8(path.join(REPO_ROOT, readmeName));
  checkMatches(readmeName, text, /\[!\[Release (v\d+\.\d+\.\d+)\]\(https:\/\/img\.shields\.io\/badge\/release-(v\d+\.\d+\.\d+)-/g, tag, 'release shield badge');
  checkMatches(readmeName, text, /Windows (v\d+\.\d+\.\d+)\]\(https:\/\/img\.shields\.io\/badge\/[^)]*Windows%20(v\d+\.\d+\.\d+)-/g, tag, 'Windows download button badge');
  checkMatches(readmeName, text, /\/releases\/download\/v(\d+\.\d+\.\d+)\/DeskPaw-(\d+\.\d+\.\d+)-windows-x64\.zip/g, version, 'ZIP download URL', 2);
  checkMatches(readmeName, text, /\/releases\/download\/v(\d+\.\d+\.\d+)\/deskpaw-(\d+\.\d+\.\d+)\.exe/g, version, 'EXE download URL', 2);
  checkMatches(readmeName, text, /DeskPaw-(\d+\.\d+\.\d+)-windows-x64\.zip/g, version, 'ZIP filename', 3);
  checkMatches(readmeName, text, /deskpaw-(\d+\.\d+\.\d+)\.exe/g, version, 'EXE filename', 3);
  checkMatches(readmeName, text, /(?:直链（|ZIP \(|EXE \()(v\d+\.\d+\.\d+)[）)]/g, tag, 'direct link version label', 2);
  checkMatches(readmeName, text, /^\|[^\n]*`(v\d+\.\d+\.\d+)`[^\n]*\/releases\/download\//gm, tag, 'download table row version', 2);
}

// 4. Built dist files (optional unless --check-dist is passed)
if (checkDistRequired || (fs.existsSync(DIST_INDEX_HTML) && fs.existsSync(DIST_MAIN_JS))) {
  if (!fs.existsSync(DIST_INDEX_HTML) || !fs.existsSync(DIST_MAIN_JS)) {
    fail('site/dist/index.html or site/dist/main.js missing; run `npm --prefix site run build` first');
  } else {
    const distHtml = readUtf8(DIST_INDEX_HTML);
    const distJs = readUtf8(DIST_MAIN_JS);
    if (distHtml.includes('__DESKPAW_RELEASE_TAG__')) {
      fail('site/dist/index.html still contains unreplaced __DESKPAW_RELEASE_TAG__');
    }
    if (!distHtml.includes(`下载 Windows 版 ${tag}`) || !distHtml.includes(`下载 Windows 正式版 ${tag}`)) {
      fail(`site/dist/index.html is missing expected ${tag} release labels`);
    }
    checkMatches(
      'site/dist/index.html',
      distHtml,
      /(?:下载 Windows (?:正式)?版|DeskPaw Windows)\s+(v\d+\.\d+\.\d+)/g,
      tag,
      'built HTML release label',
      4,
    );
    if (!distJs.includes(`"${version}"`)) {
      fail(`site/dist/main.js does not contain expected RELEASE_VERSION "${version}"`);
    }
    checkNoMatch(
      'site/dist/main.js',
      distJs,
      new RegExp(`(?:Download Windows|DeskPaw|下载 Windows (?:正式)?版|DeskPaw Windows)\\s+v(?!${version.replaceAll('.', '\\.')})\\d+\\.\\d+\\.\\d+`, 'g'),
      'mismatched release version in built bundle',
    );
  }
}

if (errors.length > 0) {
  console.error(`Release version check FAILED (expected ${tag} from site/src/release.ts):`);
  for (const err of errors) {
    console.error(`  - ${err}`);
  }
  process.exit(1);
}

console.log(`Release version check passed: site & READMEs are aligned on ${tag}.`);
