import type { SessionSummary } from '../../bindings';
import { projectKey } from './projects';

/**
 * Home's header line and summary counts (PRD 07 FR-1, FR-2). Pure functions, so the components
 * only render. Live sessions are those that have not ended; Ended sessions only add to "ended
 * today".
 */

/**
 * What a working session is doing, from the tool it runs now, as the Working card's sub-line
 * counts it ("2 running tests"). Listed in the order ties are broken.
 */
export const ACTIVITY_ORDER = [
  'running tests',
  'running commands',
  'editing',
  'reading',
  'searching the web',
  'running subagents',
  'using tools',
  'thinking',
] as const;

export type Activity = (typeof ACTIVITY_ORDER)[number];

const SHELL_TOOLS = new Set(['Bash', 'BashOutput', 'PowerShell']);
const EDIT_TOOLS = new Set(['Edit', 'MultiEdit', 'Write', 'NotebookEdit']);
const READ_TOOLS = new Set(['Read', 'Grep', 'Glob', 'LS', 'NotebookRead']);
const WEB_TOOLS = new Set(['WebFetch', 'WebSearch']);
const AGENT_TOOLS = new Set(['Task', 'Agent']);

/**
 * A shell command that runs tests: a test runner run as a command (`vitest`, `pnpm exec vitest`,
 * `python -m pytest`, `cargo nextest`), or a package manager's or build tool's `test` task, flags
 * before it included (`cargo test`, `pnpm --filter web test`, `go test ./...`,
 * `npm run test:unit`). Not the shell's `test` (`test -f x`), a folder or file named after a runner
 * (`ls test`, `cat vitest.config.ts`), or installing one (`pnpm add -D vitest`).
 */
const TEST_COMMAND = new RegExp(
  [
    String.raw`(?:^|[;&|(]\s*|(?:^|\s)(?:exec|npx|pnpx|bunx|dlx|cargo|-m)\s+|\b(?:uv|poetry|pipenv)\s+run\s+)(?:\S*\/)?(?:vitest|jest|pytest|mocha|rspec|nextest|playwright\s+test)(?=$|[\s;&|)])`,
    String.raw`\b(?:cargo|go|npm|pnpm|yarn|bun|deno|dotnet|make|gradlew?|mvn|swift|zig|mix|rake|tox|nox)\s+(?:--?[\w-]+(?:[=\s]+(?!(?:run\s+)?tests?(?:$|[\s:]))[^\s-]\S*)?\s+)*(?:run\s+)?test(?:s|:\S*)?(?=$|[\s;&|)])`,
  ].join('|'),
  'i',
);

/** How many activities the Working card's sub-line names, most common first. */
export const MAX_ACTIVITIES = 2;

/** What a working session is doing: from the tool it runs, else "thinking" (no tool runs). */
export function activityOf(session: SessionSummary): Activity {
  const tool = session.running_tool;
  if (!tool) return 'thinking';
  const name = tool.tool_name;
  if (SHELL_TOOLS.has(name)) {
    return TEST_COMMAND.test(tool.summary ?? '') ? 'running tests' : 'running commands';
  }
  if (EDIT_TOOLS.has(name)) return 'editing';
  if (READ_TOOLS.has(name)) return 'reading';
  if (WEB_TOOLS.has(name)) return 'searching the web';
  if (AGENT_TOOLS.has(name)) return 'running subagents';
  return 'using tools';
}

/**
 * The Working card's sub-line: the {@link MAX_ACTIVITIES} most common activities with their counts,
 * such as "2 sessions running tests · 1 session editing"; "Nothing running" without a working
 * session.
 */
export function activityLine(working: readonly SessionSummary[]): string {
  return activityText(activityParts(working));
}

/** {@link activityLine}'s parts: one per activity, with its count. */
export function activityParts(working: readonly SessionSummary[]): string[] {
  if (working.length === 0) return ['Nothing running'];
  const counts = new Map<Activity, number>();
  for (const session of working) {
    const activity = activityOf(session);
    counts.set(activity, (counts.get(activity) ?? 0) + 1);
  }
  return [...counts]
    .toSorted(
      ([a, countA], [b, countB]) =>
        countB - countA || ACTIVITY_ORDER.indexOf(a) - ACTIVITY_ORDER.indexOf(b),
    )
    .slice(0, MAX_ACTIVITIES)
    .map(([activity, count]) => `${plural(count, 'session', 'sessions')} ${activity}`);
}

export interface HomeSummary {
  readonly needsYou: {
    readonly count: number;
    /** When the longest wait began (epoch microseconds); null when nothing waits. */
    readonly longestSinceUs: number | null;
  };
  readonly working: {
    readonly count: number;
    /** What the working sessions are doing, such as "2 sessions running tests". */
    readonly activities: readonly string[];
  };
  readonly idle: {
    /** Idle sessions, Unread ones included (SHL-D2). */
    readonly count: number;
    /** Of those, the Unread ones: a message you have not seen (PRD 07 FR-5a). */
    readonly unread: number;
    /** Sessions that ended today (since local midnight), whether Home still shows them or not. */
    readonly endedToday: number;
  };
  /** How many projects have a live session. */
  readonly projects: number;
  /** The header's one line, such as "3 sessions need you · 3 working · 3 idle, across 4 projects". */
  readonly line: string;
}

export interface SummaryOptions {
  /** The start of today (local midnight), in epoch microseconds, for "ended today". */
  readonly dayStartUs: number;
}

/** When a session started waiting on you: when its request arrived, else when it entered Needs you. */
function waitingSince(session: SessionSummary): number {
  return session.attention?.since ?? session.status_since;
}

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

/**
 * The header line: what needs you, then what is working and idle, then across how many projects.
 * A status without sessions is left out, except Needs you, which says "Nothing needs you" so the
 * line always answers the question Home is for.
 */
export function summaryLine(
  needsYou: number,
  working: number,
  idle: number,
  projects: number,
): string {
  if (needsYou + working + idle === 0) return 'No live sessions';
  const parts = [
    needsYou === 0
      ? 'Nothing needs you'
      : plural(needsYou, 'session needs you', 'sessions need you'),
  ];
  if (working > 0) parts.push(`${working} working`);
  if (idle > 0) parts.push(`${idle} idle`);
  return `${parts.join(' · ')}, across ${plural(projects, 'project', 'projects')}`;
}

/** Home's counts from every session (PRD 07 FR-2): each status, longest wait, ended today. */
export function homeSummary(
  sessions: readonly SessionSummary[],
  { dayStartUs: todayUs }: SummaryOptions,
): HomeSummary {
  const needsYou: SessionSummary[] = [];
  const working: SessionSummary[] = [];
  let idle = 0;
  let unread = 0;
  let endedToday = 0;
  const projects = new Set<string>();
  for (const session of sessions) {
    if (session.status === 'ended') {
      if (session.status_since >= todayUs) endedToday += 1;
      continue;
    }
    projects.add(projectKey(session) ?? '');
    if (session.status === 'needs_you') needsYou.push(session);
    else if (session.status === 'working') working.push(session);
    else {
      idle += 1;
      if (session.unread) unread += 1;
    }
  }
  const longestSinceUs = needsYou.length === 0 ? null : Math.min(...needsYou.map(waitingSince));
  return {
    needsYou: { count: needsYou.length, longestSinceUs },
    working: { count: working.length, activities: activityParts(working) },
    idle: { count: idle, unread, endedToday },
    projects: projects.size,
    line: summaryLine(needsYou.length, working.length, idle, projects.size),
  };
}

/**
 * The Working card's sub-line as text: each "·" stays at the end of a line (a no-break space
 * before it), so a wrapped line never starts with one.
 */
export function activityText(activities: readonly string[]): string {
  return activities.join('\u00a0· ');
}

/** "7 ended today", the Idle card's sub-line; "None ended today" for none. */
export function endedTodayText(count: number): string {
  return count === 0 ? 'None ended today' : `${count} ended today`;
}

/**
 * The Idle card's sub-line in parts (SHL-D2): "2 unread" first when any session is Unread, then
 * "7 ended today" ("none ended today" after it, "None ended today" alone).
 */
export function idleSubline(idle: HomeSummary['idle']): {
  readonly unread: string | null;
  readonly ended: string;
} {
  const ended = endedTodayText(idle.endedToday);
  if (idle.unread === 0) return { unread: null, ended };
  return {
    unread: `${idle.unread} unread`,
    ended: idle.endedToday === 0 ? 'none ended today' : ended,
  };
}

/** Local midnight of the day `nowMs` falls on, in epoch microseconds. */
export function dayStartUs(nowMs: number): number {
  const day = new Date(nowMs);
  day.setHours(0, 0, 0, 0);
  return day.getTime() * 1000;
}
