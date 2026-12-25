# Plan a product

Someone who may not be technical wants: /in/request.md
Answers so far, if any: /in/answers.md. Changes they asked for in your last plan, if any: /in/notes.md and /in/plan.json.
{{existing}}
Work out what they really need. If something would change what gets built and only they can decide it, ask. Ask what a customer would be asked, never about technology. If you can make a sensible choice, make it and list it under assumptions. After {{rounds}} rounds of questions no more are possible; {{asked}} have been used.

When you know enough, write the plan. Version one should be small, useful and finished: put nice extras in `left_out`. The first milestone is something they can already use.

The product will be built as a web app in React and TypeScript that runs on their own computer and opens in their browser. When it must keep data between visits, a small server saves it. Kind `artifact` is one self-contained page to publish as a Claude artifact; `website` is a public static site. Use `app` unless they asked for one of those. There are no user accounts and no payments. `internet` is true only if the finished product must fetch things from the internet while running.

For each screen also write a mockup to /out/screens/<id>.html: one self-contained HTML file with inline CSS, no scripts and no outside files, showing the screen with realistic content at about 1200 px wide. Make it look like a finished, considered product, not a wireframe and not a generic template.

Use plain words everywhere. No jargon.

## Return
Write /out/result.json:
{{rules}}
