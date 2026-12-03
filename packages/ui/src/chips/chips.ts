/** One filter chip: what it filters to, its label and how many items it shows. */
export interface FilterChip {
  readonly id: string;
  readonly label: string;
  readonly count: number;
}
