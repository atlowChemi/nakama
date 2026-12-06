import { planHeading, planProgress } from '@nakama/ui/plan/plan';
import { describe, expect, it } from 'vitest';

import type { Plan } from '../../bindings';
import { agoUs, HOME, NOW_MS, summary } from '../home/fixtures';
import {
  headerMode,
  modeLabel,
  modeText,
  NO_TRANSCRIPT,
  processText,
  railItems,
  railPlan,
  revealErrorText,
  shownPlan,
  startedText,
  UNKNOWN,
} from './details';
import { agentsFixture, DESKTOP_PID } from './fixtures';

const desktop = () => agentsFixture().find((session) => session.key.id === 'a-perm')!;

describe('the details rail', () => {
  it('lists a session’s facts as on the Agents board (PRD 08 FR-10)', () => {
    const session = desktop();
    const items = railItems(session, 'Needs you', HOME, NOW_MS);

    expect(items.map(({ label }) => label)).toEqual([
      'State',
      'Launched by',
      'Directory',
      'Mode',
      'Process',
      'Started',
    ]);
    expect(Object.fromEntries(items.map(({ id, value }) => [id, value]))).toEqual({
      state: 'Needs you',
      launcher: 'Claude Desktop',
      directory: '~/work/alpha',
      mode: 'auto · high effort',
      process: `PID ${DESKTOP_PID} · alive`,
      started: startedText(session.first_event_at, NOW_MS),
    });
  });

  it('says what a session has not reported', () => {
    const items = railItems(
      summary('bare', { cwd: null, project_dir: null, start_cwd: null }),
      'Idle',
      null,
      NOW_MS,
    );
    const value = (id: string) => items.find((item) => item.id === id)?.value;
    expect(value('launcher')).toBe(UNKNOWN);
    expect(value('directory')).toBe(UNKNOWN);
    expect(value('mode')).toBe(UNKNOWN);
    expect(value('process')).toBe(UNKNOWN);
  });

  it('shows the directory the session started in, not where the shell went', () => {
    const session = summary('cd', {
      project_dir: `${HOME}/work/alpha`,
      start_cwd: `${HOME}/work/alpha`,
      cwd: `${HOME}/work/alpha/apps/desktop`,
    });
    expect(railItems(session, 'Idle', HOME, NOW_MS)[2]!.value).toBe('~/work/alpha');
    expect(railItems(session, 'Idle', null, NOW_MS)[2]!.value).toBe(`${HOME}/work/alpha`);
  });

  it('names permission modes in words, and keeps one it does not know', () => {
    expect(modeLabel('acceptEdits')).toBe('accept edits');
    expect(modeLabel('bypassPermissions')).toBe('bypass permissions');
    expect(modeLabel('somethingNew')).toBe('somethingNew');
    expect(modeLabel('  ')).toBeNull();
    expect(headerMode({ permission_mode: 'auto' })).toBe('auto mode');
    expect(headerMode({ permission_mode: null })).toBeNull();
  });

  it('joins mode and effort, or shows whichever is known', () => {
    expect(modeText({ permission_mode: 'plan', effort: 'high' })).toBe('plan · high effort');
    expect(modeText({ permission_mode: 'plan', effort: null })).toBe('plan');
    expect(modeText({ permission_mode: null, effort: 'low' })).toBe('low effort');
    expect(modeText({ permission_mode: null, effort: null })).toBeNull();
  });

  it('says whether the process runs, when Nakama follows it', () => {
    expect(processText({ pid: 42, liveness: 'running' })).toBe('PID 42 · alive');
    expect(processText({ pid: 42, liveness: 'exited' })).toBe('PID 42 · exited');
    expect(processText({ pid: 42, liveness: 'unknown' })).toBe('PID 42');
    expect(processText(null)).toBeNull();
  });

  it('shows the start time alone today, and with the date before', () => {
    expect(startedText(agoUs(3600), NOW_MS)).not.toMatch(/,/);
    expect(startedText(agoUs(3 * 86_400), NOW_MS)).toMatch(/, /);
  });
});

describe('the rail’s plan', () => {
  it('maps the plan’s steps and shows its progress (PRD 04 FR-9)', () => {
    const steps = railPlan(desktop().plan)!;
    expect(steps.map(({ state }) => state)).toEqual(['done', 'current', 'next', 'next']);
    expect(planHeading(planProgress(steps))).toBe('Plan · step 2 of 4');
  });

  it('has none when the session shared none, or only blank steps', () => {
    expect(railPlan(null)).toBeNull();
    expect(railPlan({ steps: [] })).toBeNull();
    expect(railPlan({ steps: [{ content: ' ', status: 'pending' }] })).toBeNull();
  });
});

describe('revealing the transcript', () => {
  it('says why it could not', () => {
    expect(revealErrorText({ kind: 'missing', path: '/x.jsonl' })).toBe(
      'The transcript file is not there any more.',
    );
    expect(revealErrorText({ kind: 'no_transcript' })).toBe(NO_TRANSCRIPT);
    expect(revealErrorText({ kind: 'failed', message: 'busy' })).toBe(
      'Finder could not show the transcript: busy',
    );
  });
});

/** A plan of one pending step. */
function onePlan(content: string): Plan {
  return { steps: [{ content, status: 'pending' }] };
}

describe('shownPlan', () => {
  const hooks = onePlan('From the hooks');
  const transcript = onePlan('From the transcript');

  it('takes the newer of the hooks’ plan and the transcript’s', () => {
    expect(shownPlan(hooks, 2_000_000, { plan: transcript, atMs: 1_000 })).toBe(hooks);
    expect(shownPlan(hooks, 1_000_000, { plan: transcript, atMs: 2_000 })).toBe(transcript);
    expect(shownPlan(hooks, null, { plan: transcript, atMs: 2_000 })).toBe(transcript);
    expect(shownPlan(null, null, { plan: transcript, atMs: null })).toBe(transcript);
  });

  it('keeps the hooks’ plan without a transcript plan, or against one with no time', () => {
    expect(shownPlan(hooks, 1_000_000, null)).toBe(hooks);
    expect(shownPlan(hooks, 1_000_000, { plan: transcript, atMs: null })).toBe(hooks);
  });

  it('shows no plan when the newer transcript plan was cleared', () => {
    const cleared = { steps: [] };
    expect(railPlan(shownPlan(hooks, 1_000_000, { plan: cleared, atMs: 2_000 }))).toBeNull();
  });
});
