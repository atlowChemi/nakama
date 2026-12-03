/** Where a tool call stands. */
export type ToolCallState = 'running' | 'succeeded' | 'failed' | 'denied';

/** How a message reads: the user's own, or one from someone else (another session, an agent). */
export type MessageTone = 'own' | 'other';

/** A duration in words, for a tool call's line: "420 ms", "1.2 s", "3 min 4 s". */
export function durationText(ms: number): string {
  if (ms < 1000) return `${Math.max(0, Math.round(ms))} ms`;
  if (ms < 10_000) return `${(Math.floor(ms / 100) / 10).toFixed(1)} s`;
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return rest === 0 ? `${minutes} min` : `${minutes} min ${rest} s`;
}

/** What became of an agent's questions. */
export type QuestionState = 'pending' | 'answered' | 'skipped' | 'declined';

/** One question an agent asked, as a question card shows it. */
export interface ShownQuestion {
  readonly question: string;
  readonly header?: string | null;
  readonly multiSelect: boolean;
  readonly options: readonly string[];
  /** The options picked. */
  readonly picked: readonly string[];
  /** An answer that is none of the options (typed by the user). */
  readonly other?: string | null;
  /** This question was skipped. */
  readonly skipped?: boolean;
}

/**
 * The options an answer picked, and any text that is none of them. A multi-select answer lists
 * its labels joined by commas, as Claude Code records it.
 */
export function pickedOptions(
  options: readonly string[],
  answer: string | null,
  multiSelect: boolean,
): { picked: string[]; other: string | null } {
  if (answer === null) return { picked: [], other: null };
  if (options.includes(answer)) return { picked: [answer], other: null };
  if (multiSelect) {
    const parts = answer.split(',').map((part) => part.trim());
    if (parts.every((part) => options.includes(part))) return { picked: parts, other: null };
  }
  return { picked: [], other: answer };
}
