// Runs one program for release/auto.mjs: node release/within.mjs MILLISECONDS PROGRAM [ARGUMENTS...]
// When the time is over, it ends the program and everything that one started, writes "late" to file 3
// and ends with 1. spawnSync's own time limit ends only the program itself: the rest runs on.
import { spawn, spawnSync } from 'node:child_process';
import { writeSync } from 'node:fs';

const [time, program, ...list] = process.argv.slice(2);
const windows = process.platform === 'win32';
// Outside Windows it leads a process group of its own, which is what is ended.
const child = spawn(program, list, { stdio: 'inherit', detached: !windows });

const ask = (name, args) => spawnSync(name, args, { encoding: 'utf8', timeout: 30_000 }).stdout ?? '';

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
  const found = new Set([child.pid]);
  for (let more = true; more;) {
    more = false;
    for (const [id, parent] of pairs) {
      if (found.has(parent) && !found.has(id)) more = !!found.add(id);
    }
  }
  return [...found];
}

function end() {
  if (!child.pid) return;
  if (windows) {
    spawnSync('taskkill', ['/T', '/F', ...tree().flatMap((id) => ['/PID', String(id)])], { stdio: 'ignore', timeout: 30_000 });
    return;
  }
  try {
    process.kill(-child.pid, 'SIGKILL');
  } catch (error) {
    if (error.code !== 'ESRCH') throw error;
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
  writeSync(3, 'late');
  end();
  process.exit(1);
}, Number(time));
child.on('error', (error) => {
  console.error(error.message);
  process.exit(127);
});
child.on('exit', (code) => {
  clearTimeout(timer);
  process.exit(code ?? 1);
});
