#!/usr/bin/env node
// Vendor the app's OWN ffmpeg into `src-tauri/bin` before a bundle build.
//
// Transcription and media editing must never depend on what the user happened
// to install: a voice note arrives as OGG/Opus and every STT endpoint wants
// PCM WAV, so the converter has to be part of the product. The bundle ships the
// binary under `<resources>/bin`, `media_edit` prefers that copy, and the
// runtime one-shot download stays as the fallback for a build that skipped this
// step (see `media_edit::locate_ffmpeg_binary`).
//
// Idempotent: an existing `bin/ffmpeg[.exe]` is left alone, so repeated builds
// cost nothing. A download failure WARNS instead of failing the build — losing
// the network must not block a release, and the fallback still works.

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const binDir = path.join(root, 'src-tauri', 'bin');
const exe = process.platform === 'win32' ? 'ffmpeg.exe' : 'ffmpeg';

/// Archive for the current platform/architecture, mirroring the set the
/// `ffmpeg-sidecar` crate uses at runtime so a build and a fallback download
/// produce the same binaries.
function archiveFor(platform, arch) {
  const key = `${platform}-${arch}`;
  const table = {
    'win32-x64': ['zip', 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip'],
    'win32-arm64': ['zip', 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip'],
    'linux-x64': [
      'tar.xz',
      'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-n9.0-latest-linux64-gpl-9.0.tar.xz',
    ],
    'linux-arm64': [
      'tar.xz',
      'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-n9.0-latest-linuxarm64-gpl-9.0.tar.xz',
    ],
    'darwin-x64': ['zip', 'https://ffmpeg.martin-riedl.de/download/macos/amd64/1789931006_9.0.2/ffmpeg.zip'],
    'darwin-arm64': ['zip', 'https://www.osxexperts.net/ffmpeg9arm.zip'],
  };
  return table[key] ?? null;
}

function alreadyVendored() {
  return fs.existsSync(path.join(binDir, exe));
}

/// Keep the extracted binaries and drop everything else the archive carried
/// (`ffplay`, docs, licences): the bundle only needs the two tools.
async function extract(archive, kind, workDir) {
  if (kind === 'zip') {
    execFileSync('unzip', ['-qo', archive, '-d', workDir], { stdio: 'inherit' });
  } else {
    execFileSync('tar', ['-xJf', archive, '-C', workDir], { stdio: 'inherit' });
  }
  for (const name of ['ffmpeg', 'ffprobe']) {
    const wanted = process.platform === 'win32' ? `${name}.exe` : name;
    const found = findFile(workDir, wanted);
    if (found) {
      const target = path.join(binDir, wanted);
      fs.copyFileSync(found, target);
      fs.chmodSync(target, 0o755);
    }
  }
}

function findFile(dir, name) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      const hit = findFile(full, name);
      if (hit) return hit;
    } else if (entry.name === name) {
      return full;
    }
  }
  return null;
}

async function main() {
  // The Tauri resource mapping names this directory, so it must exist even when
  // nothing is vendored (the runtime fallback then provisions its own copy).
  fs.mkdirSync(binDir, { recursive: true });
  if (alreadyVendored()) {
    console.log(`[ffmpeg] already vendored at ${path.join(binDir, exe)}`);
    return;
  }
  const archive = archiveFor(process.platform, process.arch);
  if (!archive) {
    console.warn(`[ffmpeg] no prebuilt archive for ${process.platform}/${process.arch}; the app will fetch one at runtime`);
    return;
  }
  const [kind, url] = archive;
  const workDir = fs.mkdtempSync(path.join(os.tmpdir(), 'codifa-ffmpeg-'));
  const file = path.join(workDir, `ffmpeg.${kind}`);
  try {
    console.log(`[ffmpeg] downloading ${url}`);
    const response = await fetch(url);
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    fs.writeFileSync(file, Buffer.from(await response.arrayBuffer()));
    await extract(file, kind, workDir);
    if (!alreadyVendored()) throw new Error('the archive did not contain ffmpeg');
    console.log(`[ffmpeg] vendored into ${binDir}`);
  } catch (error) {
    console.warn(`[ffmpeg] could not vendor a converter (${error.message}); the app will fetch one at runtime`);
  } finally {
    fs.rmSync(workDir, { recursive: true, force: true });
  }
}

await main();
