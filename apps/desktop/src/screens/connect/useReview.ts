import { getCurrentScope, onScopeDispose, type Ref, ref, shallowRef, watch } from 'vue';

import {
  commands,
  type ConnectionStatus,
  type InstallerError,
  type Review,
  type ReviewAction,
} from '../../bindings';
import { toInstallerError } from '../../installer/connection';

/** What the review would do, for the screen's copy and buttons. */
export type ReviewScope =
  /** Files change: the diff shows how. */
  | 'files'
  /**
   * No file changes, but Nakama's install markers do: its entries are in the files but
   * unrecorded (Connect), or recorded but gone from the files (Disconnect). Still confirmable.
   */
  | 'markers'
  /** Confirming would write nothing. */
  | 'nothing';

/** The scope of `review`. */
export function reviewScope(review: Review): ReviewScope {
  if (review.empty) return 'nothing';
  return review.files.length > 0 ? 'files' : 'markers';
}

export interface ReviewState {
  /** The preview shown; null while loading or after an error. */
  readonly review: Readonly<Ref<Review | null>>;
  /** True while the preview loads. */
  readonly loading: Readonly<Ref<boolean>>;
  /**
   * True while a confirm runs. The review must stay open until it settles: the write happens
   * either way, and only an open review can report it.
   */
  readonly confirming: Readonly<Ref<boolean>>;
  /** Why the last preview or confirm failed. */
  readonly error: Readonly<Ref<InstallerError | null>>;
  /** True when a file changed since the preview and the review shows the new one. */
  readonly changed: Readonly<Ref<boolean>>;
  /** Plans again and shows the new preview. */
  readonly load: () => Promise<void>;
  /** Starts {@link load}; for button handlers. */
  readonly retry: () => void;
  /**
   * Confirms the preview shown. Resolves to the new status once it is written; to null when it was
   * not (a file changed and the review now shows the new preview, or an error).
   */
  readonly confirm: () => Promise<ConnectionStatus | null>;
  /** Starts {@link confirm} and calls `onApplied` once it is written; for button handlers. */
  readonly submit: () => void;
  /**
   * Drops the preview in the backend. Returns false, doing nothing, while a confirm runs: the
   * caller must then stay open.
   */
  readonly cancel: () => boolean;
}

export interface ReviewOptions {
  /** Called with the new status once a confirm is written. */
  readonly onApplied?: (status: ConnectionStatus) => void;
  /** Called when a confirm starts (true) and settles (false). */
  readonly onConfirming?: (confirming: boolean) => void;
}

function dropPreview(id: string): void {
  commands.installerCancel(id).catch(() => {
    // Nothing to undo: the backend drops a stale preview on the next one anyway.
  });
}

/**
 * A Connect or Disconnect review: previews `action` through `installer_preview` (the plan stays
 * in the backend; this holds only its id), confirms through `installer_confirm`, and drops it
 * through `installer_cancel`, also when the calling scope ends, even if the preview arrives
 * after that.
 */
export function useReview(action: ReviewAction, options: ReviewOptions = {}): ReviewState {
  const review = shallowRef<Review | null>(null);
  const loading = ref(true);
  const confirming = ref(false);
  const error = shallowRef<InstallerError | null>(null);
  const changed = ref(false);
  // Applied or dropped: there is no preview left to cancel.
  let settled = false;
  let disposed = false;

  watch(confirming, (busy) => options.onConfirming?.(busy));

  async function load(): Promise<void> {
    loading.value = true;
    error.value = null;
    changed.value = false;
    try {
      const preview = await commands.installerPreview(action);
      // The review closed while the preview was planned: drop it at once.
      if (disposed) dropPreview(preview.id);
      else review.value = preview;
    } catch (cause) {
      review.value = null;
      error.value = toInstallerError(cause);
    } finally {
      loading.value = false;
    }
  }

  async function confirm(): Promise<ConnectionStatus | null> {
    const shown = review.value;
    if (!shown || confirming.value || shown.empty) return null;
    confirming.value = true;
    error.value = null;
    try {
      const outcome = await commands.installerConfirm(shown.id);
      if (outcome.outcome === 'applied') {
        settled = true;
        options.onApplied?.(outcome.status);
        return outcome.status;
      }
      review.value = outcome.review;
      changed.value = true;
      return null;
    } catch (cause) {
      error.value = toInstallerError(cause);
      return null;
    } finally {
      confirming.value = false;
    }
  }

  function cancel(): boolean {
    if (confirming.value) return false;
    const shown = review.value;
    if (shown && !settled) dropPreview(shown.id);
    settled = true;
    return true;
  }

  function submit(): void {
    void confirm();
  }

  function retry(): void {
    void load();
  }

  if (getCurrentScope()) {
    onScopeDispose(() => {
      disposed = true;
      // A confirm in flight keeps its preview: the backend applies it or answers with a new one.
      if (!confirming.value) cancel();
    });
  }
  void load();

  return { review, loading, confirming, error, changed, load, retry, confirm, submit, cancel };
}
