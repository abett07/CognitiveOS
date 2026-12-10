# Quiet Intelligence design contract

This archived design contract comes from `6aafb08`. Consult the [workspace layout decision](workspace-layout-study.md) for the integrated navigation and [the consolidation inventory](../consolidation/README.md) for runtime provenance.

CognitiveOS is one local-first assistant, not a controller console with chat attached. The distinctive pattern is a **work record**: substantial content in the center, durable run status beside the request and an on-demand evidence inspector. The inspector shows what happened and the next permitted action, not purported reasoning.

**First implementation gate:** real local multi-turn reply with a durable pending record, observable state, verified final response, honest no-inference state and restart recovery. Entering text into a transcript does not pass. The first slice can be native form POST → redirect → GET, with explicit Refresh status. Stream updates only after a reviewed same-origin enhancement preserves the no-script fallback and strict CSP.

- [Product vision](product-vision.md)
- [Current frontend audit](frontend-audit.md) and [reference research](reference-research.md)
- [Information architecture](information-architecture.md) and [user journeys](user-journeys.md)
- [Design tokens](design-tokens.md), [components](component-contracts.md) and [interactions](interaction-patterns.md)
- [Accessibility](accessibility.md), [responsive behavior](responsive-behavior.md) and [performance](frontend-performance.md)

This is the product contract, not release acceptance. See the local independent QA ledger for 197-requirement verdicts. No new npm, font, analytics or frontend runtime dependency is required by this design.
