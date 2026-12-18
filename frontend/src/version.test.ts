import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const root = process.cwd(); // frontend/
const readJson = (path: string) => JSON.parse(readFileSync(path, 'utf8'));

describe('release metadata', () => {
  it('keeps the version consistent across package.json, Cargo.toml and tauri.conf.json', () => {
    const packageJson = readJson(join(root, 'package.json'));
    const tauriConfig = readJson(join(root, '..', 'src-tauri', 'tauri.conf.json'));
    const cargoToml = readFileSync(join(root, '..', 'src-tauri', 'Cargo.toml'), 'utf8');
    const cargoVersion = cargoToml.match(/^version\s*=\s*"([^"]+)"/m)?.[1];

    expect(cargoVersion).toBeTruthy();
    expect(tauriConfig.version).toBe(packageJson.version);
    expect(cargoVersion).toBe(packageJson.version);
  });

  it('declares the FlowForge product, identifier and NSIS bundle', () => {
    const tauriConfig = readJson(join(root, '..', 'src-tauri', 'tauri.conf.json'));

    expect(tauriConfig.productName).toBe('FlowForge');
    expect(tauriConfig.identifier).toBe('com.flowforge.studio');
    expect(tauriConfig.bundle.active).toBe(true);
    expect(tauriConfig.bundle.targets).toContain('nsis');
    expect(tauriConfig.bundle.icon.some((icon: string) => icon.endsWith('.ico'))).toBe(true);
    expect(tauriConfig.bundle.publisher).toBe('FlowForge');
  });
});
