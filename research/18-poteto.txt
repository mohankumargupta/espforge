1. Codebase shape (the right thing is the easy thing)

• Type systems, making illegal states unrepresentable, refinement types
• Refactoring, deep modules, clear module boundaries
• Codemods for repo-wide changes, done with tools that edit the syntax tree instead of find-and-replace
• Deleting dead code and legacy APIs so agents can't copy the wrong pattern

2. Static analysis (catches problems before anything runs)

• Type checking, custom lint rules, formatters
• Architecture and import-boundary checks, dependency rules
• Dead code and unused-export detection

3. Testing (checks behavior on examples)

• Integration, and end-to-end tests (less unit tests)
• Snapshot/expect and golden tests
• Property-based testing, fuzzing
• Model-based testing, differential testing (comparing two implementations), contract tests
• Mutation testing, which checks whether your tests would actually catch a bug

4. Formal methods (proves behavior on all inputs)

• Model checking with TLA+
• Proof assistants like Lean or Coq
• SMT solvers like Z3, design by contract

5. Runtime (checks what actually happens in production)

• Runtime verification, assertions, invariants
• Deterministic simulation testing (FoundationDB and Antithesis do this), record and replay
• Observability and tracing, feature flags, canary releases

6. The feedback loop (what makes all of the above usable by agents)

• CI gates, hermetic and reproducible builds, sandboxed environments
• Fast test loops, evals

7. Agent judgment

• Rules, skills, prompts, and code review, only for things no tool above can decide
