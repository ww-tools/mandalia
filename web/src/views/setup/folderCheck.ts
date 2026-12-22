// What can be said about a folder from its text alone, as the person types. It mirrors the first checks of the
// setup server (`folder_text_problem` in crates/setup/src/model.rs); the server still decides, with the machine in view.
import type { OsName } from './types.ts';

export type FolderProblem = 'empty' | 'too_long' | 'network' | 'relative' | 'parent';

export function folderTextProblem(text: string, os: OsName): FolderProblem | null {
  if (text.trim() === '') return 'empty';
  if (text.length > 240 || hasControl(text)) return 'too_long';
  if (text.startsWith('\\\\') || text.startsWith('//')) return 'network';
  const absolute = os === 'windows' ? /^[A-Za-z]:[\\/]/.test(text) : text.startsWith('/');
  if (!absolute) return 'relative';
  if (text.split(/[\\/]/).includes('..')) return 'parent';
  return null;
}

export function separatorOf(os: OsName): string {
  return os === 'windows' ? '\\' : '/';
}

export function trimFolder(text: string, os: OsName): string {
  const trimmed = text.trim().replace(/[\\/]+$/, '');
  return /^[A-Za-z]:$/.test(trimmed) || trimmed === '' ? trimmed + separatorOf(os) : trimmed;
}

export function sameFolder(a: string, b: string, os: OsName): boolean {
  return os === 'windows' ? trimFolder(a, os).toLowerCase() === trimFolder(b, os).toLowerCase() : trimFolder(a, os) === trimFolder(b, os);
}

/** The folder mandalia ends up in: the chosen one if it is already named mandalia, else one of that name inside it. */
export function installTarget(text: string, os: OsName): string {
  const folder = trimFolder(text, os);
  const last = (folder.split(/[\\/]/).pop() ?? '').toLowerCase();
  if (last === 'mandalia') return folder;
  return folder.endsWith(separatorOf(os)) ? `${folder}mandalia` : `${folder}${separatorOf(os)}mandalia`;
}

export function joinFolder(parent: string, name: string, os: OsName): string {
  return parent.endsWith('/') || parent.endsWith('\\') ? `${parent}${name}` : `${parent}${separatorOf(os)}${name}`;
}

function hasControl(text: string): boolean {
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (code < 32 || code === 127) return true;
  }
  return false;
}

/** Whether text is a whole number within a range, as typed in a number box. */
export function wholeNumberIn(text: string, min: number, max: number): boolean {
  return /^\d+$/.test(text.trim()) && Number(text) >= min && Number(text) <= max;
}

/** A web address that is safe to open from a link: http or https only, whatever the server sent. */
export function safeWebAddress(url: string): string | null {
  try {
    const parsed = new URL(url);
    return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? parsed.href : null;
  } catch {
    return null;
  }
}
