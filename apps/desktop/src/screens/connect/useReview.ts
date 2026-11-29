import { getCurrentScope, onScopeDispose, type Ref, ref, shallowRef } from 'vue';

import {
  commands,
  type ConnectionStatus,
  type InstallerError,
  type Review,
  type ReviewAction,
} from '../../bindings';
import { toInstallerError } from '../../installer/connection';

export interface ReviewState {
  /** The preview shown; null while loading or after an error. */
  readonly review: Readonly<Ref<Review | null>>;
  /** True while the preview loads. */
  readonly loading: Readonly<Ref<boolean>>;
  /** True while a confirm runs. */
  readonly confirming: Readonly<Ref<boolean>>;
  /** Why the last preview or confirm failed. */
  readonly error: Readonly<Ref<InstallerError | null>>;
  /** True when a file changed since the preview and the review shows the new one. */
  readonly changed: Readonly<Ref<boolean>>;
  /** Plans again and shows the new preview. */
  readonly load: () => Promise<void>;
  /**
   * Confirms the preview shown. Resolves to the new status once it is written; to null when it was
   * not (a file changed and the review now shows the new preview, or an error).
   */
  readonly confirm: () => Promise<ConnectionStatus | null>;
  /** Starts {@link load}; for button handlers. */
  readonly retry: () => void;
  /** Starts {@link confirm} and calls `onApplied` once it is written; for button handlers. */
  readonly submit: () => void;
  /** Drops the preview in the backend. */
  readonly cancel: () => void;
}

export interface ReviewOptions {
  /** Called with the new status once a confirm is written. */
  readonly onApplied?: (status: ConnectionStatus) => void;
}

/**
 * A Connect or Disconnect review: previews `action` through `installer_preview` (the plan stays
 * in the backend; this holds only its id), confirms through `installer_confirm`, and drops it
 * through `installer_cancel`, also when the calling scope ends.
 */
export function useReview(action: ReviewAction, options: ReviewOptions = {}): ReviewState {
  const review = shallowRef<Review | null>(null);
  const loading = ref(true);
  const confirming = ref(false);
  const error = shallowRef<InstallerError | null>(null);
  const changed = ref(false);
  let settled = false;

  async function load(): Promise<void> {
    loading.value = true;
    error.value = null;
    changed.value = false;
    try {
      review.value = await commands.installerPreview(action);
    } catch (cause) {
      review.value = null;
      error.value = toInstallerError(cause);
    } finally {
      loading.value = false;
    }
  }

  async function confirm(): Promise<ConnectionStatus | null> {
    const shown = review.value;
    if (!shown || confirming.value) return null;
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

  function cancel(): void {
    const shown = review.value;
    if (!shown || settled) return;
    settled = true;
    commands.installerCancel(shown.id).catch(() => {
      // Nothing to undo: the backend drops a stale preview on the next one anyway.
    });
  }

  function submit(): void {
    void confirm();
  }

  function retry(): void {
    void load();
  }

  if (getCurrentScope()) onScopeDispose(cancel);
  void load();

  return { review, loading, confirming, error, changed, load, retry, confirm, submit, cancel };
}
