// 配布バイナリに含まれるライブラリのライセンス文を1つのテキストにまとめる。
// 使い方: node scripts/licenses.mjs <出力ファイル>
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

// LICENSE、LICENSE-MIT、LICENSE.md、COPYING など。同じ接頭辞を持つソースコードは除く。
const LICENSE_FILE = /^(licen[cs]es?|copying|copyright|notice|patents|unlicense)([-._].*)?$/i;
const SOURCE_FILE = /\.(rs|c|cc|cpp|h|hpp|py|js|mjs|cjs|ts|go|sh|cmake|json|toml|yml|yaml)$/i;

const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

function run(command, args) {
  return execFileSync(command, args, { cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
}

function rustPackages() {
  const host = /^host: (.+)$/m.exec(run(process.env.RUSTC || 'rustc', ['-vV']))?.[1];
  if (!host) throw new Error('rustc -vV からホストを取得できませんでした');
  const metadata = JSON.parse(
    run(process.env.CARGO || 'cargo', [
      'metadata', '--format-version', '1', '--locked', '--filter-platform', host,
    ]),
  );
  const packages = new Map(metadata.packages.map((p) => [p.id, p]));
  const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
  const members = new Set(metadata.workspace_members);
  const server = metadata.packages.find((p) => p.name === 'server' && members.has(p.id));
  if (!server) throw new Error('ワークスペースに server パッケージがありません');

  const seen = new Set([server.id]);
  const pending = [server.id];
  while (pending.length > 0) {
    for (const dep of nodes.get(pending.pop()).deps) {
      // kind は通常依存が null、それ以外が "build" か "dev"。
      if (!seen.has(dep.pkg) && dep.dep_kinds.some((k) => k.kind !== 'dev')) {
        seen.add(dep.pkg);
        pending.push(dep.pkg);
      }
    }
  }
  return [...seen]
    .filter((id) => !members.has(id))
    .map((id) => {
      const p = packages.get(id);
      const directory = path.dirname(p.manifest_path);
      const files = findLicenseFiles(directory);
      // Cargo.toml の license-file は、名前が上の規則に合わないことがある。
      if (p.license_file) {
        const declared = path.resolve(directory, p.license_file);
        if (existsSync(declared) && !files.includes(declared)) files.push(declared);
      }
      return { kind: 'Rust', name: p.name, version: p.version, license: p.license, directory, files };
    });
}

function npmPackages() {
  const frontend = path.join(root, 'frontend');
  const lock = JSON.parse(readFileSync(path.join(frontend, 'package-lock.json'), 'utf8'));
  const result = [];
  for (const [location, entry] of Object.entries(lock.packages)) {
    if (location === '' || entry.dev || entry.link) continue;
    const name = entry.name ?? location.split('node_modules/').pop();
    const directory = path.join(frontend, location);
    const manifestPath = path.join(directory, 'package.json');
    if (!existsSync(manifestPath)) {
      // 他のOS向けの任意依存は、インストールされずバイナリにも入らない。
      if (entry.optional) continue;
      throw new Error(`npm パッケージ ${name} がありません。frontend で npm ci を実行してください`);
    }
    const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'));
    if (manifest.version !== entry.version) {
      throw new Error(`npm パッケージ ${name} の版がロックファイルと違います。npm ci を実行してください`);
    }
    const license = entry.license ?? manifest.license;
    result.push({
      kind: 'npm',
      name,
      version: entry.version,
      license: typeof license === 'string' ? license : null,
      directory,
      files: findLicenseFiles(directory),
    });
  }
  return result;
}

function findLicenseFiles(directory) {
  const found = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      // node_modules の中は別のパッケージで、ロックファイルから個別にたどる。
      if (entry.name !== 'node_modules') found.push(...findLicenseFiles(full));
    } else if (entry.isFile() && LICENSE_FILE.test(entry.name) && !SOURCE_FILE.test(entry.name)) {
      found.push(full);
    }
  }
  return found;
}

// SPDX式の中に、GPL系を含まない選び方があれば true。AND は OR より強く結び付く。
// 解釈できない式は null。
function canAvoidCopyleft(expression) {
  const tokens = expression.replaceAll('/', ' OR ').match(/\(|\)|[^\s()]+/g) ?? [];
  let position = 0;
  let valid = true;
  const next = () => tokens[position++];
  const accept = (word) => {
    if (tokens[position]?.toUpperCase() !== word) return false;
    position += 1;
    return true;
  };
  const primary = () => {
    const token = next();
    if (token === '(') {
      const value = or();
      if (next() !== ')') valid = false;
      return value;
    }
    if (token === undefined || token === ')') valid = false;
    if (accept('WITH')) next();
    return !/^(A|L)?GPL/i.test(token ?? '');
  };
  const and = () => {
    let value = primary();
    while (accept('AND')) value = primary() && value;
    return value;
  };
  const or = () => {
    let value = and();
    while (accept('OR')) value = and() || value;
    return value;
  };
  const value = or();
  return valid && position === tokens.length ? value : null;
}

function readText(file) {
  const bytes = readFileSync(file);
  let text;
  try {
    text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    text = bytes.toString('latin1');
  }
  return text.replace(/\r\n?/g, '\n').replace(/[ \t]+$/gm, '').replace(/^\n+|\n+$/g, '');
}

function main() {
  const [output, ...rest] = process.argv.slice(2);
  if (!output || rest.length > 0) {
    console.error('使い方: node scripts/licenses.mjs <出力ファイル>');
    process.exitCode = 2;
    return;
  }

  const packages = [...rustPackages(), ...npmPackages()].sort(
    (a, b) => compare(a.kind, b.kind) || compare(a.name, b.name) || compare(a.version, b.version),
  );

  const errors = [];
  const withoutFile = [];
  const texts = new Map();
  for (const p of packages) {
    const label = `${p.name} ${p.version} (${p.kind})`;
    // npm の "SEE LICENSE IN <file>" はSPDX式ではなく、ファイルが表記にあたる。
    const spdx = p.license && !/^SEE LICENSE IN /i.test(p.license) ? p.license : null;
    if (spdx) {
      const allowed = canAvoidCopyleft(spdx);
      if (allowed === null) errors.push(`${label}: ライセンス表記を解釈できません: ${spdx}`);
      if (allowed === false) errors.push(`${label}: GPL系しか選べません: ${spdx}`);
    }
    if (p.files.length === 0) {
      if (!p.license) errors.push(`${label}: ライセンス表記もライセンスファイルもありません`);
      withoutFile.push(label);
    }
    const relative = p.files
      .map((file) => [path.relative(p.directory, file).split(path.sep).join('/'), file])
      .sort((a, b) => compare(a[0], b[0]));
    for (const [name, file] of relative) {
      const text = readText(file);
      if (text === '') continue;
      if (!texts.has(text)) texts.set(text, []);
      texts.get(text).push(`${label}: ${name}`);
    }
  }

  if (errors.length > 0) {
    console.error(`エラー: ライセンスを確認してください\n${errors.map((e) => `  ${e}`).join('\n')}`);
    process.exitCode = 1;
    return;
  }

  const rule = '='.repeat(78);
  const lines = [
    '第三者ライセンス',
    '',
    'このプログラムには、次のライブラリが含まれます (ビルドにだけ使うものを含みます)。',
    'ライブラリに同梱されたソースのうち、配布物に含まれないもののライセンス文が入る場合があります。',
  ];
  // IJGライセンスが、実行形式の配布時に文書へ記載することを求めている文。
  if (packages.some((p) => p.name === 'mozjpeg-sys')) {
    lines.push('', 'This software is based in part on the work of the Independent JPEG Group.');
  }
  lines.push('', rule, '概要 (名前、版、ライセンス表記)', rule, '');
  for (const p of packages) {
    const note = p.files.length === 0 ? ' [ライセンス文の同梱なし]' : '';
    lines.push(`${p.name} ${p.version} (${p.kind}): ${p.license ?? '表記なし'}${note}`);
  }
  lines.push('', rule, 'ライセンス本文', rule);
  // Map は挿入順を保つため、並び順は毎回同じになる。
  for (const [text, owners] of texts) {
    lines.push('', rule, ...owners, rule, '', text);
  }

  mkdirSync(path.dirname(path.resolve(output)), { recursive: true });
  writeFileSync(output, `${lines.join('\n')}\n`);

  if (withoutFile.length > 0) {
    console.error(
      `警告: ライセンス文が同梱されていないパッケージ:\n${withoutFile.map((l) => `  ${l}`).join('\n')}`,
    );
  }
  console.error(`${packages.length} パッケージ、${texts.size} 種類の本文を書き出しました`);
}

try {
  main();
} catch (error) {
  console.error(`エラー: ${error.message}`);
  process.exitCode = 1;
}
