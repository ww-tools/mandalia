// enforces: U4 (a failure keeps its kind so the page can say what it means), A18 (a typed folder is checked as it is typed)
import { describe, expect, it } from 'vitest';
import { createWizardClient, isWizardError } from './client.ts';
import { folderTextProblem, installTarget, sameFolder, trimFolder } from './folderCheck.ts';
import { firstOpenPage, neighbour, PAGES, pageDef, pageState, STATIONS } from './model.ts';
import { createMockWizard } from './mock-server.ts';

describe('folderTextProblem', () => {
  it('accepts a whole folder and refuses what the setup program refuses', () => {
    expect(folderTextProblem('C:\\Users\\you\\mandalia', 'windows')).toBeNull();
    expect(folderTextProblem('/home/you/mandalia', 'linux')).toBeNull();
    expect(folderTextProblem('', 'windows')).toBe('empty');
    expect(folderTextProblem('projects', 'windows')).toBe('relative');
    expect(folderTextProblem('/home/you', 'windows')).toBe('relative');
    expect(folderTextProblem('\\\\server\\share', 'windows')).toBe('network');
    expect(folderTextProblem('//server/share', 'linux')).toBe('network');
    expect(folderTextProblem('C:\\a\\..\\b', 'windows')).toBe('parent');
    expect(folderTextProblem(`C:\\${'a'.repeat(300)}`, 'windows')).toBe('too_long');
    expect(folderTextProblem('C:\\a\nb', 'windows')).toBe('too_long');
  });
  it('says where mandalia ends up, as the setup program does', () => {
    expect(installTarget('C:\\Programs', 'windows')).toBe('C:\\Programs\\mandalia');
    expect(installTarget('C:\\Programs\\', 'windows')).toBe('C:\\Programs\\mandalia');
    expect(installTarget('C:\\Programs\\Mandalia', 'windows')).toBe('C:\\Programs\\Mandalia');
    expect(installTarget('C:', 'windows')).toBe('C:\\mandalia');
    expect(installTarget('/opt', 'linux')).toBe('/opt/mandalia');
    expect(trimFolder('  /opt/x/  ', 'linux')).toBe('/opt/x');
    expect(sameFolder('C:\\A\\', 'c:\\a', 'windows')).toBe(true);
    expect(sameFolder('/A', '/a', 'linux')).toBe(false);
  });
});

describe('the pages', () => {
  it('are eleven, in the order of spec 10, in five stations that follow one another', () => {
    expect(PAGES.map((p) => p.id)).toEqual(['welcome', 'look', 'folders', 'preflight', 'dependencies', 'instance', 'runtime', 'forge', 'options', 'project', 'finish']);
    const order = PAGES.map((p) => STATIONS.indexOf(p.station));
    expect([...order].sort((a, b) => a - b)).toEqual(order);
    expect(new Set(PAGES.map((p) => p.station)).size).toBe(5);
  });
  it('offer Skip for now only on the optional steps', () => {
    expect(PAGES.filter((p) => p.optional).map((p) => p.id)).toEqual(['runtime', 'forge', 'project']);
  });
  it('step back and forward, and stop at the ends', () => {
    expect(neighbour('welcome', -1)).toBe('welcome');
    expect(neighbour('finish', 1)).toBe('finish');
    expect(neighbour('folders', 1)).toBe('preflight');
  });
  it('find where setup was left from the steps, and believe a server that names the page', () => {
    const fresh = createMockWizard().snapshot();
    expect(firstOpenPage(fresh)).toBe('welcome');
    const midway = createMockWizard({ done: ['folders', 'preflight'] }).snapshot();
    expect(firstOpenPage(midway)).toBe('dependencies');
    expect(pageState(midway, pageDef('preflight'))).toBe('done');
    const skipped = createMockWizard({ done: ['folders', 'preflight', 'dependencies', 'instance'] }).snapshot();
    expect(firstOpenPage(skipped)).toBe('runtime');
    expect(firstOpenPage(createMockWizard({ currentPage: 'look' }).snapshot())).toBe('look');
  });
});

describe('the setup client', () => {
  const answer = (status: number, body: unknown): typeof fetch => () => Promise.resolve(new Response(JSON.stringify(body), { status }));
  it('turns a closed window into "unreachable", and a refused session into "signed_out"', async () => {
    const down = createWizardClient(() => Promise.reject(new TypeError('Failed to fetch')));
    await expect(down.state()).rejects.toMatchObject({ failure: 'unreachable' });
    const out = createWizardClient(answer(403, { error: 'Not signed in.' }));
    await expect(out.state()).rejects.toMatchObject({ failure: 'signed_out', status: 403 });
  });
  it('keeps the reason of a refused answer, and the kind of every other failure', async () => {
    const invalid = createWizardClient(answer(422, { error: 'instance name: use 1 to 32 letters' }));
    const failure: unknown = await invalid.finish().catch((e: unknown) => e);
    expect(isWizardError(failure)).toBe(true);
    expect(failure).toMatchObject({ failure: 'invalid', message: 'instance name: use 1 to 32 letters' });
    await expect(createWizardClient(answer(409, { error: 'x' })).finish()).rejects.toMatchObject({ failure: 'busy' });
    await expect(createWizardClient(answer(404, { error: 'x' })).finish()).rejects.toMatchObject({ failure: 'missing' });
    await expect(createWizardClient(answer(500, {})).finish()).rejects.toMatchObject({ failure: 'server', message: '' });
  });
  it('reads with GET and writes with POST and a JSON body, to the addresses the setup server has', async () => {
    const seen: { url: string; init: RequestInit | undefined }[] = [];
    const client = createWizardClient((url, init) => {
      seen.push({ url, init });
      return Promise.resolve(new Response('{"ok":true}', { status: 200 }));
    });
    await client.state();
    await client.run('folders');
    await client.skip('runtime');
    await client.install(true);
    await client.removeCredential('forge', 'github');
    await client.folders('C:\\');
    expect(seen.map((s) => `${s.init?.method ?? 'GET'} ${s.url}`)).toEqual([
      'GET /api/state',
      'POST /api/run',
      'POST /api/skip',
      'POST /api/install',
      'POST /api/credential/remove',
      'POST /api/folders',
    ]);
    expect(seen[3]?.init?.body).toBe('{"accept_terms":true}');
  });
});
