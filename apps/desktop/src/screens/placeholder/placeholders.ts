/** The screens the sidebar links to that later plans build. */
export type PlannedScreen = 'summary' | 'agents' | 'usage' | 'stats';

export interface Placeholder {
  readonly title: string;
  /** The question the screen answers, as the spec puts it. */
  readonly question: string;
  /** What the screen will show, in a sentence. */
  readonly coming: string;
}

/** Each planned screen's title and a short description of what is coming (spec, Experience). */
export const PLACEHOLDERS: Readonly<Record<PlannedScreen, Placeholder>> = {
  summary: {
    title: 'Summary',
    question: 'What am I in the middle of?',
    coming:
      'One card per workstream, with its phases, pull requests and next step, and short notes on what cuts across them.',
  },
  agents: {
    title: 'Agents',
    question: 'What is each session doing?',
    coming:
      'Every session in a list you can filter by status, with its conversation, the question or permission it is waiting on, and a composer to reply.',
  },
  usage: {
    title: 'Usage',
    question: 'How close am I to my limits?',
    coming:
      'Your usage limits per provider, with a projection of when you would reach them, and an API-equivalent cost estimate by day, model and project.',
  },
  stats: {
    title: 'Stats',
    question: 'How am I doing?',
    coming: 'Your commits, pull requests and reviews over time, compared only with your own past.',
  },
};
