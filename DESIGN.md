# CognitiveOS — Quiet Intelligence

CognitiveOS is one local-first assistant, not a controller console with chat attached. The distinctive pattern is a **work record**: substantial content in the center, durable run status beside the request and an on-demand evidence inspector. The inspector shows what happened and the next permitted action, not purported reasoning.

**First implementation gate:** real local multi-turn reply with a durable pending record, observable state, verified final response, honest no-inference state and restart recovery. Entering text into a transcript does not pass. The first slice can be native form POST → redirect → GET, with explicit Refresh status. Stream updates only after a reviewed same-origin enhancement preserves the no-script fallback and strict CSP.

- [Product vision](docs/design/product-vision.md)
- [Current frontend audit](docs/design/frontend-audit.md) and [reference research](docs/design/reference-research.md)
- [Information architecture](docs/design/information-architecture.md) and [user journeys](docs/design/user-journeys.md)
- [Design tokens](docs/design/design-tokens.md), [components](docs/design/component-contracts.md) and [interactions](docs/design/interaction-patterns.md)
- [Accessibility](docs/design/accessibility.md), [responsive behavior](docs/design/responsive-behavior.md) and [performance](docs/design/frontend-performance.md)

This is the product contract, not release acceptance. See the local independent QA ledger for 197-requirement verdicts. No new npm, font, analytics or frontend runtime dependency is required by this design.
