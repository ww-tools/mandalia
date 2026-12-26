// The signature of a release, so that mandalia installs only what the person made.
//   node release/sign.mjs key             makes the pair of keys, once
//   node release/sign.mjs check <folder>  is this release complete and fit to publish? prints owner/name
//   node release/sign.mjs sign <folder>   writes release.json.sig beside release.json
//   node release/sign.mjs verify <folder> does the signature fit the key in this copy of mandalia?
// The private key stays with the person, outside this folder: MANDALIA_KEY or ~/.mandalia-release/key.pem.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from 'node:crypto';
import { createReadStream, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const publicFile = join(root, 'crates/engine/release-key.pub');
const privateFile = resolve(process.env.MANDALIA_KEY || join(homedir(), '.mandalia-release', 'key.pem'));
const stop = (why) => { console.error(why); process.exit(1); };
const publicKey = () => (existsSync(publicFile) ? readFileSync(publicFile, 'utf8').trim() : '');
const spki = (key) => (key.type === 'public' ? key : createPublicKey(key)).export({ type: 'spki', format: 'der' }).toString('base64');

function privateKey() {
  if (!existsSync(privateFile)) stop(`There is no key at ${privateFile}. Make one with: node release/sign.mjs key`);
  return createPrivateKey(readFileSync(privateFile));
}

function makeKey() {
  const from = relative(root, privateFile);
  if (!from.startsWith('..') && !isAbsolute(from)) stop('The private key must lie outside this folder, so that it is never saved with the code.');
  if (existsSync(privateFile)) stop(`There is a key already, at ${privateFile}. It is kept: installed copies of mandalia trust only it.`);
  if (publicKey()) stop(`This copy of mandalia already trusts a key (${publicFile}). Bring its private key to ${privateFile}.`);
  const pair = generateKeyPairSync('ed25519');
  mkdirSync(dirname(privateFile), { recursive: true, mode: 0o700 });
  writeFileSync(privateFile, pair.privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600, flag: 'wx' });
  writeFileSync(publicFile, `${spki(pair.publicKey)}\n`);
  console.log(`The private key is at ${privateFile}. Keep a copy somewhere safe and give it to nobody.`);
  console.log('Next, save the public key with the code, then make a release:');
  console.log('  git commit -m "The key that releases are signed with" -- crates/engine/release-key.pub');
}

async function sha256(file) {
  const hash = createHash('sha256');
  for await (const part of createReadStream(file)) hash.update(part);
  return hash.digest('hex');
}

async function check(folder) {
  const release = JSON.parse(readFileSync(join(folder, 'release.json'), 'utf8'));
  const trusted = publicKey();
  if (!trusted || !release.key) stop('This release was built without a key, so nobody could update with it. Run node release/sign.mjs key, save the public key, and build again.');
  if (release.key !== trusted || spki(privateKey()) !== trusted) stop('The key of this release, of this folder and your private key are not the same. Build the release again with your key.');
  const repo = /^https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/releases\/latest\/download\/$/.exec(release.releases)?.[1];
  if (!repo) stop(`This release looks for new versions at "${release.releases}", which is not a place on GitHub.`);
  const files = { 'engine.tar.gz': release.engine_sha256, 'step.tar.gz': release.step_sha256, 'db.tar.gz': release.db_sha256, 'compose.yaml': release.compose_sha256 };
  for (const [name, sum] of Object.entries(files)) {
    const file = join(folder, name);
    if (!existsSync(file)) stop(`${name} is missing.`);
    if (statSync(file).size >= 2 ** 31) stop(`${name} is too large: GitHub takes at most 2 GB a file.`);
    if ((await sha256(file)) !== sum) stop(`${name} is not the file this release was built with. Build it again.`);
  }
  console.log(repo);
}

const [command, folder] = process.argv.slice(2);
if (command === 'key') makeKey();
else if (!folder) stop('Use: node release/sign.mjs key | check <folder> | sign <folder> | verify <folder>');
else if (command === 'check') await check(folder);
else if (command === 'sign') {
  const signature = sign(null, readFileSync(join(folder, 'release.json')), privateKey());
  writeFileSync(join(folder, 'release.json.sig'), `${signature.toString('base64')}\n`);
} else if (command === 'verify') {
  const key = publicKey() || stop('This copy of mandalia has no public key.');
  const signature = Buffer.from(readFileSync(join(folder, 'release.json.sig'), 'utf8'), 'base64');
  const ok = verify(null, readFileSync(join(folder, 'release.json')), createPublicKey({ key: Buffer.from(key, 'base64'), format: 'der', type: 'spki' }), signature);
  if (!ok) stop('The signature does not fit.');
} else stop(`There is no "${command}".`);
