// The unit definition as the Rust side writes it (`units/definition.rs`, serde), and what the
// Units screen asks of it. Rust alone reads and writes YAML: nothing here parses a unit.

export type UnitInput = 'issue' | 'repository' | 'base' | 'local-build' | 'ci-environment';
export type UnitActivation = 'run-start' | 'on-demand' | 'harness' | 'run-end';
export type UnitRelationType = 'directs' | 'reviews' | 'observes';
export type UnitAction =
  | 'assign-work' | 'request-review' | 'file-followup' | 'merge-pr'
  | 'edit-worktree' | 'build' | 'test' | 'push-branch' | 'open-pr' | 'update-pr'
  | 'run-checks' | 'test-ci-environment' | 'post-verdict'
  | 'post-evaluation'
  | 'read-diff' | 'read-ci' | 'inspect-deployment' | 'read-usage' | 'read-run-outcomes';

export interface UnitMember {
  role: string;
  activation: UnitActivation;
  max_sessions: number;
  skills: string[];
  requests: UnitAction[];
}

export interface UnitRelation {
  from: string;
  type: UnitRelationType;
  to: string[];
}

export interface UnitDelivery {
  rights: 'delegated';
  scope: 'assigned-issue-in-bound-repository';
  push_after: 'build-and-tests';
  merge: 'merge' | 'squash' | 'rebase';
  bar: 'approve' | 'no-p1-p2';
  followups: 'file';
  ci: 'all';
  max_rounds: number;
  at_max_rounds: 'ask-operator';
  review_session: 'fresh-per-head';
  evidence: 'per-head';
  complete_after: 'merge' | 'deployed-tests';
}

export interface UnitDefinition {
  apiVersion: 'agent-mcr/v1alpha1';
  kind: 'Unit';
  metadata: { name: string };
  spec: {
    label: string;
    summary: string;
    agent: 'claude';
    inputs: UnitInput[];
    members: Record<string, UnitMember>;
    relations: UnitRelation[];
    delivery: UnitDelivery;
    skills: Record<string, { description: string; text: string }>;
  };
}

export interface DraftPreview {
  digest: string;
  skills: string;
  inference: string[];
  guidance: string[];
  checked: string[];
  blockers: string[];
}

/**
 * The answer for one text: the unit, or why it is not one (`Definition::parse`).
 * `gaps` is what `check_roles` says of this installation's roles, as it says it
 * (`members.<id>.role: …`); null when the roles could not be read.
 */
export type UnitRead = { definition: UnitDefinition; gaps: string[] | null } & Partial<DraftPreview> | { error: string };

/** The Rust side. A promise rejects only when the question could not be answered. */
export interface UnitCodec {
  parse: (text: string) => Promise<UnitRead>;
}

/** A word of the file as people read it: `merge-pr` is "Merge PR" */
export function words(word: string): string {
  const text = word.replace(/-/g, ' ').replace(/\b(pr|ci|p\d)\b/g, (short) => short.toUpperCase());
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** The line an error names, if it names one */
export function faultLine(error: string): number | null {
  const found = /(?:^| at )line (\d+)/.exec(error);
  return found ? Number(found[1]) : null;
}
