# Answers, file 001

## Q1. How should the tokenizer's C `encode` entry point change?

- a. Add `encode_with_len` (and a decode that returns a length); keep the old symbols as deprecated.
- b. Change the signatures of `encode`/`decode` in place (breaks the C ABI).

**Answer: a.**

## Q2. What should this branch cover?

- a. Tokenizer `encode` + `decode` + token strings + an invalid-UTF-8 error + header fixes.
- b. Only the `encode` NUL truncation, as a minimal diff.
- c. The tokenizer plus the templating, parsing and vision C interface paths.

**Answer: c.**

## Q3. Implement now, or plan first?

- a. Implement now, with tests.
- b. Write it up as a plan first.

**Answer: b.** Planning session `pts-9549-nul-ffi`.
