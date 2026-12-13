const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');

const { buildWindowsPortableArchive, collectPortableFiles } = require('./build_windows_portable.cjs');

test('builds a portable archive with the executable, resources and loader DLL', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'cockpit-portable-'));
  const releaseDir = path.join(root, 'release');
  const outputDir = path.join(root, 'output');
  fs.mkdirSync(path.join(releaseDir, 'resources', 'scripts'), { recursive: true });
  fs.writeFileSync(path.join(releaseDir, 'cockpit_tools.exe'), 'exe');
  fs.writeFileSync(path.join(releaseDir, 'cockpit-cli.exe'), 'cli');
  fs.writeFileSync(path.join(releaseDir, 'WebView2Loader.dll'), 'dll');
  fs.writeFileSync(path.join(releaseDir, 'cockpit-cliproxy.exe'), 'retired Go engine');
  fs.writeFileSync(path.join(releaseDir, 'resources', 'sidecar.exe'), 'sidecar');
  fs.writeFileSync(path.join(releaseDir, 'resources', 'scripts', 'helper.cjs'), 'helper');

  assert.deepEqual(
    collectPortableFiles({
      releaseDir,
      executablePath: path.join(releaseDir, 'cockpit_tools.exe'),
    }).map((file) => file.archivePath),
    ['cockpit_tools.exe', 'cockpit-cli-bundled.exe', 'resources/scripts/helper.cjs', 'resources/sidecar.exe', 'WebView2Loader.dll'],
  );

  const archivePath = buildWindowsPortableArchive({
    releaseDir,
    outputDir,
    version: '1.2.3',
  });
  assert.equal(path.basename(archivePath), 'Cockpit.Tools_1.2.3_x64-portable.zip');
  const archive = fs.readFileSync(archivePath).toString('latin1');
  assert.match(archive, /Cockpit\.Tools_1\.2\.3_x64-portable\/cockpit_tools\.exe/);
  assert.match(archive, /Cockpit\.Tools_1\.2\.3_x64-portable\/cockpit-cli-bundled\.exe/);
  assert.match(archive, /Cockpit\.Tools_1\.2\.3_x64-portable\/resources\/sidecar\.exe/);
  assert.match(archive, /Cockpit\.Tools_1\.2\.3_x64-portable\/README\.txt/);
  assert.doesNotMatch(archive, /cockpit-cliproxy/);
});

test('builds an extracted portable directory without an extra zip', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'cockpit-portable-dir-'));
  const releaseDir = path.join(root, 'release');
  const outputDir = path.join(root, 'output');
  fs.mkdirSync(path.join(releaseDir, 'resources', 'scripts'), { recursive: true });
  fs.writeFileSync(path.join(releaseDir, 'cockpit_tools.exe'), 'exe');
  fs.writeFileSync(path.join(releaseDir, 'cockpit-cli.exe'), 'cli');
  fs.writeFileSync(path.join(releaseDir, 'resources', 'sidecar.exe'), 'sidecar');
  fs.writeFileSync(path.join(releaseDir, 'resources', 'scripts', 'helper.cjs'), 'helper');

  const outputPath = buildWindowsPortableArchive({
    releaseDir,
    outputDir,
    version: '1.2.3',
    layout: 'directory',
  });

  assert.ok(fs.statSync(outputPath).isDirectory());
  assert.equal(path.basename(outputPath), 'Cockpit.Tools_1.2.3_x64-portable');
  assert.equal(fs.readFileSync(path.join(outputPath, 'cockpit_tools.exe'), 'utf8'), 'exe');
  assert.equal(fs.readFileSync(path.join(outputPath, 'cockpit-cli-bundled.exe'), 'utf8'), 'cli');
  assert.equal(fs.readFileSync(path.join(outputPath, 'resources', 'sidecar.exe'), 'utf8'), 'sidecar');
  assert.equal(fs.readFileSync(path.join(outputPath, 'resources', 'scripts', 'helper.cjs'), 'utf8'), 'helper');
  assert.match(fs.readFileSync(path.join(outputPath, 'README.txt'), 'utf8'), /Cockpit Tools portable edition/);

  // Directory layout must not leave a zip behind: upload-artifact supplies the
  // only zip layer when the artifact is downloaded.
  assert.deepEqual(fs.readdirSync(outputDir), ['Cockpit.Tools_1.2.3_x64-portable']);
});

test('rejects an unknown layout', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'cockpit-portable-bad-layout-'));
  const releaseDir = path.join(root, 'release');
  const outputDir = path.join(root, 'output');
  fs.mkdirSync(releaseDir, { recursive: true });
  fs.writeFileSync(path.join(releaseDir, 'cockpit_tools.exe'), 'exe');
  fs.writeFileSync(path.join(releaseDir, 'cockpit-cli.exe'), 'cli');

  assert.throws(
    () => buildWindowsPortableArchive({ releaseDir, outputDir, version: '1.2.3', layout: 'tar' }),
    /Unknown layout: tar/,
  );
});
