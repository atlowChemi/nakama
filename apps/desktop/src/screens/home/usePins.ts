import { type Ref, readonly, ref } from 'vue';

import { commands, type PinnedProject } from '../../bindings';

export interface Pins {
  /** The pinned projects' keys, the first pinned first; empty until they are read. */
  readonly pinned: Readonly<Ref<readonly string[]>>;
  /** Why the pins could not be read or changed, in words; null when nothing failed. */
  readonly error: Readonly<Ref<string | null>>;
  /** Pins `project` (by its key) when it is not pinned, else unpins it. */
  toggle(project: string): Promise<void>;
}

function keys(pins: readonly PinnedProject[]): string[] {
  return pins.map((pin) => pin.project);
}

function describe(cause: unknown): string {
  if (typeof cause === 'object' && cause !== null && 'kind' in cause) {
    if (cause.kind === 'unavailable') return 'Nakama could not open its session database.';
    if ('message' in cause && typeof cause.message === 'string') return cause.message;
  }
  return String(cause);
}

/**
 * Home's pinned projects (PRD 07 FR-5b), kept in the session database so they survive restarts.
 * Read once; each change returns the new list, which replaces it. Call it in a component's setup.
 */
export function usePins(): Pins {
  const pinned = ref<readonly string[]>([]);
  const error = ref<string | null>(null);
  // Changes run one at a time, in the order asked, so a quick pin then unpin ends unpinned.
  let queue: Promise<void> = Promise.resolve();

  async function load(): Promise<void> {
    try {
      pinned.value = keys(await commands.listPinnedProjects());
      error.value = null;
    } catch (cause) {
      error.value = `Pinned projects could not be read: ${describe(cause)}`;
    }
  }

  async function change(project: string): Promise<void> {
    try {
      const next = pinned.value.includes(project)
        ? await commands.unpinProject(project)
        : await commands.pinProject(project);
      pinned.value = keys(next);
      error.value = null;
    } catch (cause) {
      error.value = `The project could not be pinned or unpinned: ${describe(cause)}`;
    }
  }

  function toggle(project: string): Promise<void> {
    queue = queue.then(() => change(project));
    return queue;
  }

  queue = load();
  return { pinned: readonly(pinned), error: readonly(error), toggle };
}
