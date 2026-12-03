/** One fact of a {@link DetailList}: "Directory" and "~/code/acme-api". */
export interface DetailItem {
  /** Names the fact among the others, for keys and tests. */
  readonly id: string;
  readonly label: string;
  /** The value as text; a `value` slot can show more (a live time). */
  readonly value: string;
}
