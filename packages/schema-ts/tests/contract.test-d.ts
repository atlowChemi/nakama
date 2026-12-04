// The wire contract, pinned by hand (PRD 02 AC-4). `pnpm codegen` rewrites the generated types on
// its own, so this test is what makes a contract change deliberate: it fails until it is edited to
// match. Every check is exact (`toEqualTypeOf`), so an added, removed or retyped field fails too.
//
// `field?: T | null` is an optional field that also accepts `null` on input; `field?: T` does not.
// Bodies and messages are intersections (`{ kind } & Body`), compared structurally with `.branded`.

import { describe, expectTypeOf, test } from 'vitest';

import type {
  AttentionOption,
  AttentionRequest,
  BackgroundSubagent,
  Batch,
  ChildSession,
  Decision,
  EventBody,
  Message,
  PermissionDecision,
  PermissionDecisionRequest,
  Plan,
  PlanChange,
  PlanStep,
  PlanStepStatus,
  QuestionOrigin,
  RejectReason,
  Rejection,
  ReportingTool,
  Request,
  RequestBody,
  Response,
  ResponseBody,
  SessionEvent,
  SessionKey,
  Source,
  SubagentActivity,
  SubagentState,
  Timestamp,
  ToolOutcome,
} from '../src/index.ts';

/** The body of one event kind. */
type Body<K extends EventBody['kind']> = Extract<EventBody, { kind: K }>;

describe('batch and messages', () => {
  test('a batch is a list of messages, with an optional request', () => {
    expectTypeOf<Batch>().toEqualTypeOf<{ messages: Message[]; request?: Request | null }>();
  });

  test('messages are tagged by type', () => {
    expectTypeOf<Message['type']>().toEqualTypeOf<'session_event'>();
    expectTypeOf<Extract<Message, { type: 'session_event' }>>().branded.toEqualTypeOf<
      { type: 'session_event' } & SessionEvent
    >();
  });
});

describe('session event envelope', () => {
  test('has every envelope field and the nested body', () => {
    expectTypeOf<SessionEvent>().toEqualTypeOf<{
      schema_version: number;
      id: string;
      timestamp_us: Timestamp;
      session: SessionKey;
      tool: ReportingTool;
      pid?: number | null;
      cwd?: string | null;
      project_dir?: string | null;
      host_session_id?: string | null;
      host_title?: string | null;
      parent_session?: SessionKey | null;
      inbox_socket?: string | null;
      body: EventBody;
    }>();
  });

  test('a started session is a host session id and an optional title', () => {
    expectTypeOf<ChildSession>().toEqualTypeOf<{
      host_session_id: string;
      title?: string | null;
    }>();
  });

  test('timestamps are plain numbers, not bigint', () => {
    expectTypeOf<Timestamp>().toEqualTypeOf<number>();
  });

  test('a session key is a source and an id', () => {
    expectTypeOf<SessionKey>().toEqualTypeOf<{ source: Source; id: string }>();
    expectTypeOf<Source>().toEqualTypeOf<'claude-code' | 'opencode'>();
  });

  test('the reporting tool is tagged by kind', () => {
    expectTypeOf<ReportingTool>().toEqualTypeOf<
      | { kind: 'claude_code' }
      | { kind: 'claude_code_background_job' }
      | { kind: 'other_agent'; name: string }
      | { kind: 'unknown'; process_name?: string | null }
    >();
  });
});

describe('event bodies', () => {
  test('the kinds are exactly these ten', () => {
    expectTypeOf<EventBody['kind']>().toEqualTypeOf<
      | 'session.started'
      | 'session.updated'
      | 'session.ended'
      | 'turn.started'
      | 'tool.started'
      | 'tool.finished'
      | 'attention.requested'
      | 'attention.resolved'
      | 'turn.finished'
      | 'turn.failed'
    >();
  });

  test('session.started', () => {
    expectTypeOf<Body<'session.started'>>().branded.toEqualTypeOf<{
      kind: 'session.started';
      title?: string | null;
      source?: string | null;
      transcript_path?: string | null;
      permission_mode?: string | null;
      effort?: string | null;
    }>();
  });

  test('session.updated', () => {
    expectTypeOf<Body<'session.updated'>>().branded.toEqualTypeOf<{
      kind: 'session.updated';
      title?: string | null;
      transcript_path?: string | null;
      permission_mode?: string | null;
      effort?: string | null;
      plan?: Plan | null;
      subagent?: SubagentActivity | null;
      plan_change?: PlanChange | null;
    }>();
  });

  test('session.ended', () => {
    expectTypeOf<Body<'session.ended'>>().branded.toEqualTypeOf<{
      kind: 'session.ended';
      reason?: string | null;
    }>();
  });

  test('turn.started', () => {
    expectTypeOf<Body<'turn.started'>>().branded.toEqualTypeOf<{
      kind: 'turn.started';
      prompt_id?: string | null;
      prompt_preview?: string | null;
      title?: string | null;
      permission_mode?: string | null;
      effort?: string | null;
      task_notification?: boolean;
    }>();
  });

  test('tool.started', () => {
    expectTypeOf<Body<'tool.started'>>().branded.toEqualTypeOf<{
      kind: 'tool.started';
      tool_use_id?: string | null;
      tool_name: string;
      summary?: string | null;
      prompt_id?: string | null;
      agent_id?: string | null;
      input_digest?: string | null;
      folders?: string[];
    }>();
  });

  test('tool.finished', () => {
    expectTypeOf<Body<'tool.finished'>>().branded.toEqualTypeOf<{
      kind: 'tool.finished';
      tool_use_id?: string | null;
      tool_name: string;
      outcome: ToolOutcome;
      child_session?: ChildSession | null;
      agent_id?: string | null;
      background_agent?: string | null;
    }>();
  });

  test('attention.requested', () => {
    expectTypeOf<Body<'attention.requested'>>().branded.toEqualTypeOf<{
      kind: 'attention.requested';
      tool_use_id?: string | null;
      request: AttentionRequest;
      prompt_id?: string | null;
      agent_id?: string | null;
      input_digest?: string | null;
      mcp_server?: string | null;
      reminder?: boolean;
    }>();
  });

  test('attention.resolved', () => {
    expectTypeOf<Body<'attention.resolved'>>().branded.toEqualTypeOf<{
      kind: 'attention.resolved';
      tool_use_id?: string | null;
      prompt_id?: string | null;
      mcp_server?: string | null;
      no_reminder?: boolean;
    }>();
  });

  test('turn.finished', () => {
    expectTypeOf<Body<'turn.finished'>>().branded.toEqualTypeOf<{
      kind: 'turn.finished';
      last_message_preview?: string | null;
      background_subagents?: BackgroundSubagent[] | null;
    }>();
  });

  test('turn.failed', () => {
    expectTypeOf<Body<'turn.failed'>>().branded.toEqualTypeOf<{
      kind: 'turn.failed';
      error?: string | null;
    }>();
  });
});

describe('types inside bodies', () => {
  test('a plan is its steps, each with a status', () => {
    expectTypeOf<Plan>().toEqualTypeOf<{ steps: PlanStep[] }>();
    expectTypeOf<PlanStep>().toEqualTypeOf<{ content: string; status: PlanStepStatus }>();
    expectTypeOf<PlanStepStatus>().toEqualTypeOf<'pending' | 'in_progress' | 'completed'>();
  });

  test('a sub-agent starts or stops', () => {
    expectTypeOf<SubagentActivity>().toEqualTypeOf<{
      agent_id: string;
      agent_type?: string | null;
      state: SubagentState;
    }>();
    expectTypeOf<SubagentState>().toEqualTypeOf<'started' | 'stopped'>();
  });

  test('a turn end lists the sub-agents still running in the background', () => {
    expectTypeOf<BackgroundSubagent>().toEqualTypeOf<{
      agent_id: string;
      agent_type?: string | null;
    }>();
  });

  test('a tool call succeeds or fails', () => {
    expectTypeOf<ToolOutcome>().toEqualTypeOf<'succeeded' | 'failed'>();
  });

  test('an attention request is a permission, a question or a held message, tagged by type', () => {
    // `options` and `multi_select` are always sent; they are optional because serde defaults them
    // on input. Neither accepts `null`.
    expectTypeOf<AttentionRequest>().toEqualTypeOf<
      | {
          type: 'permission';
          tool_name?: string | null;
          summary?: string | null;
          message?: string | null;
        }
      | {
          type: 'question';
          origin: QuestionOrigin;
          question: string;
          options?: AttentionOption[];
          multi_select?: boolean;
        }
      | {
          type: 'held_message';
          message?: string | null;
        }
    >();
    expectTypeOf<QuestionOrigin>().toEqualTypeOf<
      'ask_user_question' | 'end_of_turn' | 'mcp_elicitation'
    >();
    expectTypeOf<AttentionOption>().toEqualTypeOf<{
      label: string;
      description?: string | null;
    }>();
  });
});

describe('requests and responses', () => {
  test('a request has a version, an id, a timeout and a body', () => {
    expectTypeOf<Request>().toEqualTypeOf<{
      schema_version: number;
      id: string;
      timeout_ms: number;
      body: RequestBody;
    }>();
  });

  test('request kinds are tagged by kind', () => {
    expectTypeOf<RequestBody['kind']>().toEqualTypeOf<'permission_decision'>();
    expectTypeOf<Extract<RequestBody, { kind: 'permission_decision' }>>().branded.toEqualTypeOf<
      { kind: 'permission_decision' } & PermissionDecisionRequest
    >();
    expectTypeOf<PermissionDecisionRequest>().toEqualTypeOf<{ event_id: string }>();
  });

  test('a response has a version, the request id and a body', () => {
    expectTypeOf<Response>().toEqualTypeOf<{
      schema_version: number;
      id: string;
      body: ResponseBody;
    }>();
  });

  test('response kinds are an answer or a rejection, tagged by kind', () => {
    expectTypeOf<ResponseBody['kind']>().toEqualTypeOf<'permission_decision' | 'rejected'>();
    expectTypeOf<Extract<ResponseBody, { kind: 'permission_decision' }>>().branded.toEqualTypeOf<
      { kind: 'permission_decision' } & PermissionDecision
    >();
    expectTypeOf<Extract<ResponseBody, { kind: 'rejected' }>>().branded.toEqualTypeOf<
      { kind: 'rejected' } & Rejection
    >();
    expectTypeOf<PermissionDecision>().toEqualTypeOf<{ decision: Decision }>();
    expectTypeOf<Decision>().toEqualTypeOf<
      | 'allow'
      | 'deny'
      | 'undecided'
      | ({ answer: { option: string } } & { other?: never })
      | ({ other: { text: string } } & { answer?: never })
    >();
    expectTypeOf<Rejection>().toEqualTypeOf<{ reason: RejectReason; message: string }>();
    expectTypeOf<RejectReason>().toEqualTypeOf<'invalid' | 'unsupported' | 'unavailable'>();
  });
});
