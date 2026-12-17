// The shipped unit for the tests and the standalone page. The JSON is what the Rust
// `Definition` gave for feature-delivery.yaml: its serde value, its `to_yaml`, its own
// errors for four edits, and `check_roles` for an installation without the evaluator's role
// whose validator has no scratch worktree. It stands in for a parser: it knows these texts only.
import raw from '../../../src-tauri/src/units/feature-delivery.yaml?raw';
import rust from './feature-delivery.fixture.json';
import type { UnitCodec, UnitDefinition } from './unit';

// A checkout on Windows may have CRLF; the texts here have LF
export const shipped = raw.replace(/\r\n/g, '\n');
export const { exported, gaps, faults } = rust;
export const definition = rust.definition as UnitDefinition;

export const broken = ({ from, to }: { from: string; to: string }) => shipped.replace(from, to);

export const fixtureCodec = (roleGaps: string[] | null): UnitCodec => ({
  parse: async text => {
    if (text === shipped || text === exported) return { definition, gaps: roleGaps };
    const fault = faults.find(f => broken(f) === text);
    return { error: fault?.error ?? 'the fixture does not know this text' };
  },
  serialize: async () => exported,
});
