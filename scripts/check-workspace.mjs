// Check the resolved dependency trees, including optional and transitive
// dependencies. Run on both native systems so target-specific edges count.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const cwd = fileURLToPath(new URL('../src-tauri/', import.meta.url))
const cargo = (...args) => execFileSync('cargo', [...args, '--locked'], { cwd, encoding: 'utf8', maxBuffer: 8 << 20 })
const meta = JSON.parse(cargo('metadata', '--no-deps', '--format-version', '1'))
const members = new Map(meta.packages.map(p => [p.name, p]))
const host = members.get('wakuwaku')
assert.ok(host, 'missing desktop host')
assert.deepEqual(meta.workspace_default_members, [host.id], 'a plain build must produce just her desktop')
assert.ok(host.features.default.includes('mail') && host.features.default.includes('custom-protocol'))

// The layers describe normal code dependencies, including those for the
// other operating system. Test helpers may be shared across the layers.
const layers = [
  ['foundation', 'fixtures', 'i18n', 'widgets'],
  ['network', 'settings', 'desktop', 'platform'],
  ['assets', 'agents', 'plugins', 'shell', 'connections'],
  ['runtime', 'addons', 'monitor', 'mail'],
  ['maintenance', 'app', 'taskbar', 'headless'],
  ['bridge'],
]
const layer = new Map(layers.flatMap((names, i) => names.map(name => ['waku-' + name, i])))
layer.set(host.name, layers.length)
assert.deepEqual([...members.keys()].sort(), [...layer.keys()].sort(), 'give each new member a place in the dependency graph')
// tauri-winrt-notification is a standalone WinRT helper. It has no Tauri runtime.
const framework = name => name !== 'tauri-winrt-notification' && /^(?:tauri(?:-|$)|wry$|tao$|webview2-com$|(?:gpui|cpui)(?:[-_]|$))/.test(name)
for (const pkg of members.values()) {
  assert.equal(pkg.version, host.version, pkg.name + ' is out of step with her desktop')
  for (const dep of pkg.dependencies) {
    const edge = pkg.name + ' -> ' + dep.name
    if (pkg !== host) assert.ok(!framework(dep.name), 'UI dependency outside the host: ' + edge)
    if (dep.kind !== 'dev' && members.has(dep.name)) {
      assert.ok(layer.get(dep.name) < layer.get(pkg.name), 'reversed dependency: ' + edge)
    }
  }
}

function tree(name, ...flags) {
  const lines = cargo('tree', '--edges', 'normal', '--prefix', 'none', '--format', '{p}', '-p', name, ...flags)
  const names = new Set(lines.trim().split(/\r?\n/).map(s => s.split(' ')[0]))
  assert.ok(names.has(name), 'could not read the dependency tree of ' + name)
  return names
}

const libraries = cargo('tree', '--workspace', '--exclude', host.name, '--edges', 'normal', '--prefix', 'none', '--format', '{p}')
for (const line of libraries.trim().split(/\r?\n/)) {
  const name = line.split(' ')[0]
  assert.ok(!framework(name), 'a library indirectly links ' + name)
}

const headless = tree('waku-headless')
const pure = new Set(['waku-headless', 'waku-fixtures', 'waku-runtime', 'waku-agents', 'waku-settings', 'waku-foundation'])
for (const name of headless) {
  assert.ok(!framework(name) && (!name.startsWith('waku-') || pure.has(name)), 'replay would pull in ' + name)
}
for (const name of ['waku-desktop', 'waku-widgets']) {
  for (const dep of tree(name)) {
    assert.ok(!framework(dep) && (!dep.startsWith('waku-') || dep === name || dep === 'waku-foundation'), name + ' would pull in ' + dep)
  }
}

const full = tree(host.name)
const lite = tree(host.name, '--no-default-features', '--features', 'custom-protocol')
for (const name of ['waku-mail', 'mail-parser', 'mail-builder', 'io-imap', 'native-tls']) {
  assert.ok(full.has(name) && !lite.has(name), 'check the optional mail dependency: ' + name)
}
for (const deps of [full, lite]) {
  for (const name of ['tauri', 'waku-app', 'waku-runtime', 'waku-bridge', 'waku-shell', 'waku-desktop']) {
    assert.ok(deps.has(name), 'missing desktop component: ' + name)
  }
  for (const name of ['waku-headless', 'waku-fixtures']) {
    assert.ok(!deps.has(name), 'test helper in the shipped application: ' + name)
  }
}

console.log('Workspace OK: ' + members.size + ' members, desktop, desktop without mail and standalone replay')
