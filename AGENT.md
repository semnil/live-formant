# Live Formant project instructions

Override of the language rule in the global rules' `rules-documents.md` — project instruction files are English only. Keep the English [basic design](README.md) and [Japanese edition](README.ja.md) paired. Pair `docs/en/` with `docs/ja/` by file name. Keep headings in the same order, link both ways at the top, and keep diagram topology, units and acceptance criteria aligned.

## Scope

- Treat the documents as a design contract. A target is not a measured result. Claim format support only for a tested build, host, system and architecture.
- Preserve the input fundamental and timing. Keep speaker models, pitch correction, resynthesis and audio transport out of the effect.
- Use Rust for signal processing, parameter semantics, state, editor behavior and layout. Keep foreign code at the [format and platform boundaries](docs/en/formats.md). Keep unsafe memory access out of the safe processing and editor modules. The processor must work with no editor.
- Never use the callback to allocate, wait for another thread, log or send audio elsewhere. Follow the [render contract](docs/en/realtime.md).

## Change checks

| Change | Update and verify together |
| --- | --- |
| Signal path or analysis | [Signal design](docs/en/signal.md) and the pitch, timbre, transition and silence checks in [verification](docs/en/verification.md) |
| Control, unit, default or persistence | [Parameter contract](docs/en/parameters.md), every adapter, session recall and automation tests. Preserve published identities. |
| Rust interface or memory ownership | [Engine boundary](docs/en/engine.md), each caller, binary layout checks and invalid-input tests |
| Format or platform | [Format contracts](docs/en/formats.md), the basic design and the host tests for each affected target |
| Editor | [Editor design](docs/en/editor.md), [interactive reference](docs/editor.html), the weak-tracking reference images, keyboard and accessibility checks in both locales |
| Scheduling, buffers or fault handling | Render contract, partition invariance, deadline measurements and the [monitor path](docs/en/monitoring.md) |
| Documentation | Check local links, full table rows and Mermaid syntax in both languages. Use the same technical identifiers in each. |

Keep machine identifiers, private recordings and host-specific investigation logs out of this tree. Use generated signals for repeatable checks. Keep claims about audible quality separate from signal measurements.
