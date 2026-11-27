# PRD 16: Stats

## Goal

Personal stats on commits, pull requests and reviews that motivate rather than rank: you compared
only with your own past.

## User stories

- As a developer, I see how much I shipped in the last 7, 30 or 90 days, and how that compares with
  the period before.
- As a developer, I see my activity rhythm, my streaks and my personal bests.
- As a developer, I see where my commits went and how much of that work I did with an agent.
- As a developer, I see who I review and who reviews me.

## Functional requirements

- **FR-1 Period.** 7, 30 or 90 days, with change against the previous period of the same length.
- **FR-2 Headline numbers.** Commits, PRs merged, open PRs (waiting on review or CI), approvals given,
  median time to merge (with "faster" or "slower").
- **FR-3 Activity heatmap** for the last 12 weeks (commits per day, five levels), with the current
  and best streak. (Streaks counted in workdays in the design: spec question Q19.)
- **FR-4 Personal bests:** most commits in a day, fastest merge, longest streak, most reviews in a
  day, each with when it happened.
- **FR-5 Commits by repo:** a donut with the total in the centre and, per repo, its count and agent
  share ("64% with an agent").
- **FR-6 Your pull requests:** a donut of merged, open and closed, with median time to merge.
- **FR-7 Co-authors:** one bubble per co-author sized by shared commits, marked agent or pairing, and
  "N of M commits had a co-author".
- **FR-8 Reviews:** "You approved" and "Approved your PRs", each person with a count bar.
- **FR-9** A footnote names the sources (GitHub and local git, including `Co-Authored-By` trailers)
  and the refresh cadence.
- **FR-10** Figures are computed from synced data (PRD 13) into `stats_cache`, refreshed hourly and on
  demand. No comparison with teammates anywhere.
- **FR-11** Charts are accessible: each has a text alternative with its numbers, and colors are not
  the only way to tell series apart.

## Acceptance criteria

- **AC-1** Computation tests over a fixture history give the expected headline numbers and deltas for
  each period.
- **AC-2** Streak and best-streak tests cover weekends, gaps, and the period boundary (per the Q19
  decision).
- **AC-3** Personal bests match the fixture (including ties: the most recent wins).
- **AC-4** Agent share per repo matches the fixture's trailers.
- **AC-5** The cache refreshes hourly (fake clock) and the screen shows the cache's age.
- **AC-6** Each chart exposes its numbers to assistive technology (axe check plus label snapshot).

## Out of scope

- Team leaderboards or any comparison with other people.
- Lines of code and other vanity metrics.

## Dependencies

- PRD 13 (git, GitHub), PRD 06 (shell).

## Untested assumptions it depends on

- **GitHub, Linear and git** sync, including `Co-Authored-By` parsing (through PRD 13).

## Open questions

- Q16 (the Stats design uses amber and blue decoratively), Q19 (identities and streak definition).

## Design references

Design canvas: Stats (dark and light).
