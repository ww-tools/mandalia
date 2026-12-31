// Runs one program, for within() of common.mjs: node release/within.mjs MILLISECONDS PROGRAM [ARGUMENTS...]
// or one line for the system's shell: node release/within.mjs MILLISECONDS --shell LINE
// When the time is over, it ends the program and everything that one started, writes "late" to file 3
// and ends with 1. spawnSync's own time limit ends only the program itself: the rest runs on.
import { spawn, spawnSync } from 'node:child_process';
import { fstatSync, writeSync } from 'node:fs';

const [time, program, ...list] = process.argv.slice(2);
const windows = process.platform === 'win32';
// Outside Windows it leads a process group of its own, which is what is ended.
// A file takes the output as it is. A pipe to the caller is not over when the program is, as one that it
// started may hold it, so it is passed on from here and the time counts until all have let go.
const piped = !fstatSync(1).isFile();
const options = { stdio: piped ? ['inherit', 'pipe', 'pipe'] : 'inherit', detached: !windows };
const child = program === '--shell' ? spawn(list[0], { ...options, shell: true }) : spawn(program, list, options);
if (piped) {
  child.stdout.pipe(process.stdout);
  child.stderr.pipe(process.stderr);
}

const ask = (name, args) => spawnSync(name, args, { encoding: 'utf8', timeout: 30_000 }).stdout ?? '';

/** Those of the pairs of id and parent that come from the program, and itself. */
function under(pairs) {
  const found = new Set([child.pid]);
  for (let more = true; more;) {
    more = false;
    for (const [id, parent] of pairs) {
      if (found.has(parent) && !found.has(id)) more = !!found.add(id);
    }
  }
  return found;
}

/** The process groups of the program and all it started: a within.mjs further down made one of its own. */
function groups() {
  const rows = ask('ps', ['-A', '-o', 'pid=,ppid=,pgid=']).split('\n').map((line) => line.trim().split(/\s+/).map(Number));
  const found = under(rows);
  return new Set([child.pid, ...rows.filter(([id]) => found.has(id)).map(([, , group]) => group)]);
}

/** The Windows ids of the program and all it started. Git's sh leaves gaps in what Windows knows of
 *  parents (a shell that starts a shell is gone), so its own list, ps, is read as well. */
function tree() {
  // Only what began after this run did: Windows gives the id of an ended program to another one.
  const since = `$s = (Get-Process -Id ${process.pid}).StartTime; Get-CimInstance Win32_Process | Where-Object { $_.CreationDate -ge $s } | ForEach-Object { "$($_.ProcessId) $($_.ParentProcessId)" }`;
  const pairs = ask('powershell', ['-NoProfile', '-Command', since]).split('\n').map((line) => line.trim().split(' ').map(Number));
  // PID PPID PGID WINPID, after a letter for the state in some lines.
  const rows = ask('sh', ['-c', 'ps']).split('\n').map((line) => /^\D?\s*(\d+)\s+(\d+)\s+\d+\s+(\d+)/.exec(line)?.slice(1).map(Number)).filter(Boolean);
  const winpid = new Map(rows.map(([pid, , win]) => [pid, win]));
  pairs.push(...rows.map(([, parent, win]) => [win, winpid.get(parent)]));
  return [...under(pairs)];
}

function end() {
  if (!child.pid) return;
  if (windows) {
    spawnSync('taskkill', ['/T', '/F', ...tree().flatMap((id) => ['/PID', String(id)])], { stdio: 'ignore', timeout: 30_000 });
    return;
  }
  for (const group of groups()) {
    try {
      process.kill(-group, 'SIGKILL');
    } catch (error) {
      if (error.code !== 'ESRCH') throw error;
    }
  }
}

// A group of its own does not get the terminal's Ctrl+C, so it is passed on.
for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
  process.on(signal, () => {
    end();
    process.exit(1);
  });
}
const timer = setTimeout(() => {
  end();
  // The caller may be gone, and then there is nobody to tell: the tree is ended first.
  try {
    writeSync(3, 'late');
  } catch {}
  process.exit(1);
}, Number(time));
child.on('error', (error) => {
  console.error(error.message);
  process.exit(127);
});
child.on('close', (code) => {
  clearTimeout(timer);
  // Not process.exit, which would drop what is still on its way to the caller.
  process.exitCode = code ?? 1;
});
