---
id: flow.conduct
title: Conduct rubric
channels: [user-prompt.edge]
when: dispatch
except: [quick.fix]
---
<!-- vibe:summary -->
conduct: dispatch → accept → advance. Accept = the order's artifact exists and its check passes. Gap → re-dispatch with the finding (max 3, then ask the human). Never write the state's artifact yourself.
<!-- /vibe:summary -->

The shared rubric for every order's `accept:` clause, injected on the same
edge turn as the orders, after them, so the clause is read first and the rule
for judging it second. One line, so a state with many tagged lessons still
fits the edge budget. It is cadence-bound like `flow.edge`: it rides the turn
after the cursor moves and not again until it moves once more.

It rides only edges whose orders dispatch a delegate (`when: dispatch`), so
idle, setup and the root-run states never see it, and not `quick.fix`, where the
root may fix up to 3 files itself (`except`).

In the JS renderer, a project `vibe.json` that replaces
`user-prompt.edge.blocks` opts out of it. The Rust prompt composer does not
implement that channel override; it reads this canonical summary directly.
