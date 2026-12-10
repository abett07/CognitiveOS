# Ordinary table skill acquisition

The built-in table route uses the ordinary note queue, authenticated worker RPC, controller-owned lease and ASDA registry. The previous worker turned an eligible gap into terminal failure. The controller now commits the gap, parent suspension, fenced lease, history and dispatch intent in a single immediate SQLite transaction. Repeating the same attempt returns the persisted state. The worker sends attempt identity rather than choosing a scope, destination, permission or candidate. The controller checks its frozen task, policy, revocation and pause. The built-in route is restricted to `notes.local` and no destination is authorized by its outbox event.

## Owner workflow

Submit a UTF-8 note beginning with `asda:table_to_xlsx` on its own line, followed by a Markdown or CSV table. An ordinary worker without the capability requests acquisition. Run these commands on the controller host against the same SQLite database.

```sh
cogctl acquisition list
cogctl acquisition prepare GAP_ID
cogctl acquisition approve GAP_ID RECIPE_DIGEST
```

Prepare selects the built-in recipe and verifies workbook cells against two independently specified examples through the existing Python ZIP/XML verifier. A ragged input must fail. Prepare reports the recipe and its SHA-256. Approval binds that recipe and version, activates the verified ASDA candidate, and requeues the original task in the same transaction. `acquisition cancel GAP_ID` retires a pending continuation. `acquisition revoke-table-skill` removes activation. Dispatch rechecks activation when consuming a built-in effect approval, so a worker holding an older registry snapshot cannot consume that approval after revocation. The workbook is assembled and verified in memory. The persisted owner artifact is the existing classification receipt. File delivery is a separate acceptance case.

## Research decisions

| Source and date | Domain and observed mechanism | Adaptation and experiment | Resource cost and limits |
|---|---|---|---|
| [Soar Architecture manual](https://soar.eecs.umich.edu/soar_manual/02_TheSoarArchitecture/) (living manual) | Symbolic production system that creates a subgoal when a decision impasse occurs | Represent the blocked capability as a durable continuation of the original CognitiveOS goal. Verify the same parent resumes and a subsequent goal reuses the skill. | One gap and one outbox event per accepted attempt. General symbolic impasse learning remains outside this route. |
| [Temporal durable execution](https://docs.temporal.io/durable-execution) (living documentation) | Workflow restart and durable progress through persisted history | Use one SQLite transaction and the existing outbox rather than add Temporal. Exercise replay, lease fencing and controller restart against the ordinary worker RPC. | No additional service. The specialized built-in continuation has one owner resolution. General research retries and effect reconciliation still require their own acceptance. |
| [W3C PROV-DM](https://www.w3.org/TR/prov-dm/) (2013) | Representation of entities, activities and responsible agents | Persist parent, attempt, scope, source type and outcome. Bind approval to the recipe digest and artifact receipt to its result digest. Independently reopen SQLite and hash the artifacts. | A small JSON outbox record. The recipe digest identifies the built-in recipe descriptor. The executable digest is tracked independently. External passage and source-revision provenance remain open. |
| [DreamCoder](https://arxiv.org/abs/2006.08381) (2020) | Learned symbolic abstractions and neural guidance for inductive program search | This slice verifies and reuses an existing deterministic recipe. Its acquisition path is a prerequisite for a later bounded program search with protected holdouts. | Two fixed synthetic workbook cases and one negative. No synthesis, statistical generalization claim or LLM calls in this path. |

## Verification

[Host: Ubuntu 26.04.1 Workstation] [Fixture: Loopback HTTP Wire Test] `python3 scripts/audit-table-acquisition.py` exercises separate CLI, controller and worker processes over loopback. Two synthetic tasks completed after approval, including one offline reuse. Four concurrent replays returned the existing state. A forged lease, paused approval, stale digest and approval of a cancelled gap were denied. A separate SQLite read checked one delivered and one cancelled acquisition event and validated the database. The test hashes both persisted classification files. See `var/acquisition/process-final.log`.

The public HTTPS fetcher, live PrismML standing watcher, protected synthesis evaluation and Scrapling parser comparison remain open. A fetched document will require its own owner-bound scope and exact-source contract at the acquisition claim. No web content participates in the present activation path.
