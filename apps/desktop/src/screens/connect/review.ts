/**
 * The review screen's model (PRD 05 FR-12..FR-16), as pure functions over the backend's `Review`:
 * counts in words, what each file is for, and the diff rows with a plain-language note above each
 * group of changes.
 */
import type {
  FilePurpose,
  Review,
  ReviewAction,
  ReviewFile,
  ReviewFinding,
  ReviewLine,
} from '../../bindings';

/**
 * Shown above the message when Connect is refused because Claude Code would not run Nakama's hooks
 * (a managed policy or the user's `disableAllHooks`, PRD 05 FR-7).
 */
export const BLOCKED_TITLE = 'Claude Code won’t run Nakama’s hooks';

/** What to do about it. */
export const BLOCKED_HINT =
  'Nothing was written. Connect works once the policy or setting above allows your own hooks.';

/** Shown above the message when Nakama runs from a disk image or a copy macOS made. */
export const TEMPORARY_TITLE = 'Nakama is running from a temporary location';

/** What to do about it. */
export const TEMPORARY_HINT =
  'Move Nakama to Applications first, open it from there, and connect again. Nothing was written.';

/** `n` with the noun, singular or plural: "1 file", "3 files". */
export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** Added and removed lines as the design writes them, "+15 −1" (with a real minus sign). */
export function countsText(added: number, removed: number): string {
  return `+${added} −${removed}`;
}

/** The same counts in words, for screen readers: "15 lines added, 1 removed". */
export function countsLabel(added: number, removed: number): string {
  if (added === 0 && removed === 0) return 'no lines changed';
  if (removed === 0) return `${plural(added, 'line')} added`;
  if (added === 0) return `${plural(removed, 'line')} removed`;
  return `${plural(added, 'line')} added, ${removed} removed`;
}

/** The header's total: "2 files · +115 −0". */
export function totalText(review: Review): string {
  return `${plural(review.files.length, 'file')} · ${countsText(review.added, review.removed)}`;
}

const PURPOSES: Record<FilePurpose, string> = {
  hooks: 'Hooks',
  guard_script: 'Guard script',
};

/** What a file is for, as the file list says it: "Hooks", "New file · Guard script". */
export function purposeText(file: ReviewFile): string {
  const purposes = file.purposes.map((purpose) => PURPOSES[purpose]).join(', ');
  if (file.kind === 'create') return purposes ? `New file · ${purposes}` : 'New file';
  if (file.kind === 'delete') return purposes ? `Removed · ${purposes}` : 'Removed';
  return purposes;
}

/** The diff header's second line: where the backup goes, or what happens to the file. */
export function backupText(file: ReviewFile): string {
  if (file.backup) return `Backed up to ${file.backup} before writing`;
  if (file.kind === 'create') return 'New file';
  return 'Removed with its backup: Nakama created it';
}

/** The events a group of hook lines adds or removes, in order: shell or exec form. */
export function hookEvents(lines: readonly ReviewLine[]): string[] {
  const events: string[] = [];
  for (const line of lines) {
    if (line.kind === 'unchanged') continue;
    const match =
      /nakama-hook'? ([A-Za-z]+)/u.exec(line.text) ??
      /"args":\s*\[\s*"([A-Za-z]+)"/u.exec(line.text);
    const event = match?.[1];
    if (event && !events.includes(event)) events.push(event);
  }
  return events;
}

/** The note above a group of changes (FR-14). `first` is the file's first group. */
export function noteText(
  action: ReviewAction,
  file: ReviewFile,
  lines: readonly ReviewLine[],
  first: boolean,
): string {
  if (file.purposes.includes('guard_script')) {
    return action === 'connect'
      ? 'Guard script: hooks run Nakama’s helper through it. If Nakama is not installed, it exits quietly, so Claude Code never fails because of it.'
      : 'Guard script: removed, as no hook runs it any more.';
  }
  const events = hookEvents(lines);
  const verb = action === 'connect' ? 'Adds' : 'Removes';
  const which =
    events.length > 0 ? ` ${verb} ${plural(events.length, 'hook')}: ${events.join(', ')}.` : '';
  if (!first) return `Hooks:${which || ` ${verb} Nakama’s entries.`}`;
  const lead =
    action === 'connect'
      ? 'Hooks: every Claude Code session reports its status to Nakama. Your own hooks stay as they are.'
      : 'Hooks: Nakama’s entries come out. Your own hooks stay as they are.';
  return `${lead}${which}`;
}

/** One row of the diff table. */
export type DiffItem =
  | { readonly type: 'line'; readonly key: string; readonly line: ReviewLine }
  | { readonly type: 'note'; readonly key: string; readonly text: string }
  | {
      readonly type: 'folded';
      readonly key: string;
      readonly index: number;
      readonly count: number;
      /** Whether its lines show (they follow as `line` items). */
      readonly open: boolean;
    };

function lineKey(line: ReviewLine): string {
  return `${line.kind}:${line.old_line ?? ''}:${line.new_line ?? ''}`;
}

/**
 * The table's rows for `file`: its lines, a note above each group of changes (the lines between
 * two folds), and its folds. A fold in `unfolded` (by row index) stays as a row, open, followed
 * by its lines.
 */
export function diffItems(
  action: ReviewAction,
  file: ReviewFile,
  unfolded: ReadonlySet<number> = new Set(),
): DiffItem[] {
  // Groups of lines between folds; folds stay where they are.
  const groups: { fold: number | null; lines: ReviewLine[] }[] = [];
  let current: ReviewLine[] = [];
  file.rows.forEach((row, index) => {
    if (row.type === 'line') {
      current.push(row.line);
      return;
    }
    groups.push({ fold: null, lines: current }, { fold: index, lines: row.lines });
    current = [];
  });
  groups.push({ fold: null, lines: current });

  const items: DiffItem[] = [];
  let first = true;
  for (const group of groups) {
    if (group.fold !== null) {
      const open = unfolded.has(group.fold);
      items.push({
        type: 'folded',
        key: `fold:${group.fold}`,
        index: group.fold,
        count: group.lines.length,
        open,
      });
      if (!open) continue;
    }
    const changed = group.lines.findIndex((line) => line.kind !== 'unchanged');
    group.lines.forEach((line, i) => {
      if (i === changed && group.fold === null) {
        items.push({
          type: 'note',
          key: `note:${lineKey(line)}`,
          text: noteText(action, file, group.lines, first),
        });
        first = false;
      }
      items.push({ type: 'line', key: lineKey(line), line });
    });
  }
  return items;
}

/** A finding in words. */
export function findingText(finding: ReviewFinding): string {
  return finding.type === 'removed_by_user'
    ? `You removed Nakama’s ${finding.entry} hook earlier. Connecting adds it back.`
    : `Nakama’s ${finding.entry} hook sits in one of your own hook groups and stays there.`;
}

/** The guarantees the footer repeats (FR-15). */
export const GUARANTEES: readonly string[] = [
  'Every file is backed up before it is written',
  'Disconnect removes exactly these lines',
  'Open sessions report from their next event',
];
