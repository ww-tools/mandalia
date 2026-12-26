# Sort what was noticed while building

While {{name}} was being built, other work was noticed. It is in /in/waiting.json. Decide what happens to each entry, so that everything that can be done without the person gets done.

- /workspace holds the product as it is now, read-only. /in/plan.json is the approved plan, /in/tickets.md every ticket there is.
- Look in the code before you decide. An entry may be fixed already, or be wrong.
- The person opens the product at http://{{slug}}.localhost:7700, reachable from their own computer only, even though its server listens on every address inside its container.

Choose one verdict for each entry:
- `build`: it can be done now. This is the normal verdict. Write a body a developer can work from, and criteria. Several entries about one part of the product become one ticket: `build` one of them with a body that covers all, and give the others `same`.
- `same`: another ticket covers it. `into` names that ticket. It must be one that is finished with it, waiting, or gets `build` or `ask` here.
- `ask`: only for a business choice, spending, something public, or something only the person has, such as a real file. Try to do without first: a realistic file can usually be made. Give the question and also the body and criteria for what is built after the answer. If one option means that it is not done at all, `drops` is its position.
- `drop`: it is already done, it is not true, or it could never touch the person. Small is no reason to drop something.

A flaw that loses work or gives a wrong result is high priority, one the person will meet is medium, the rest is low. `depends_on` is only for a ticket that cannot be built without the other one.

## Return
Write /out/result.json. When it is long, write it in several parts with a small script.
{{rules}}
