// The wire types the session summaries carry are generated twice, from the same Rust types in
// crates/nakama-schema: into `@nakama/schema-ts` (the wire contract producers write to) and into
// `src/bindings.ts` (tauri-specta, which inlines every type a command or event reaches and cannot
// import them from another package). The rule:
//
// - UI code imports these types from `src/bindings.ts`, like every other type the backend sends.
// - `@nakama/schema-ts` is the wire contract; its own type tests pin it.
//
// `pnpm check` type-checks this file, so it fails if the two copies ever differ.

import type * as ui from '@nakama/ui/status/status';
import { expectTypeOf, it } from 'vitest';

import type * as wire from '../../../packages/schema-ts/src/index';
import type * as bindings from '../src/bindings';

it('generates the shared wire types identically in bindings.ts and @nakama/schema-ts', () => {
  expectTypeOf<bindings.SessionKey>().toEqualTypeOf<wire.SessionKey>();
  expectTypeOf<bindings.Source>().toEqualTypeOf<wire.Source>();
  expectTypeOf<bindings.Timestamp>().toEqualTypeOf<wire.Timestamp>();
  expectTypeOf<bindings.ReportingTool>().toEqualTypeOf<wire.ReportingTool>();
  expectTypeOf<bindings.AttentionRequest>().toEqualTypeOf<wire.AttentionRequest>();
  expectTypeOf<bindings.AttentionOption>().toEqualTypeOf<wire.AttentionOption>();
  expectTypeOf<bindings.QuestionOrigin>().toEqualTypeOf<wire.QuestionOrigin>();
});

// `@nakama/ui` declares the types its components show, since it never imports the app (ADR 0002).
// They must stay the backend's.
it('matches the session status @nakama/ui shows to the one the backend sends', () => {
  expectTypeOf<ui.SessionStatus>().toEqualTypeOf<bindings.SessionStatus>();
});
