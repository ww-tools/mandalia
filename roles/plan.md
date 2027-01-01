# Plan a product

Someone who may not be technical wants: /in/request.md
Answers so far, if any: /in/answers.md. Changes they asked for in your last plan, if any: /in/notes.md and /in/plan.json.
{{existing}}
{{interview}}
Ask what a customer would be asked, never about technology: who it is for, how they will use it, what matters most, what may be left out. Give each question answers they can click. If something open would not change what gets built, choose sensibly and list it under assumptions. After {{rounds}} rounds no more questions are possible; {{asked}} have been used.

When you know enough, write the plan. Version one is small, useful and finished; extras go in `left_out`. The first milestone is something they can already use.

The product is a React and TypeScript web app that runs on their computer, in their browser. When it must keep data between visits, a small server saves it. Kind `artifact` is one self-contained page to publish as a Claude artifact; `website` is a public static site. Use `app` unless they asked for one of those. There are no user accounts and no payments. Ordinarily the app gets 1 processor and 1 GB. Choose the simplest `tools` that do the job; most need only web. Screens are always React, TypeScript and the shared design. Say in `assumptions` when it truly needs more processors, memory or the NVIDIA graphics card (it must work without one too).

`internet` is true only if the finished product must fetch things from the internet while running.
Judgement on data that keeps arriving: a timed check files a ticket; code does what code can.

When it needs outside information or a service, find it and put each site in `sources`: prefer ones without a key, then a published API, a download, reading pages. No question is needed: the person sees the sites when approving.

For each screen also write a mockup to /out/screens/<id>.html: one self-contained HTML file with inline CSS, no scripts and no outside files, showing the screen with realistic content at about 1200 px wide. Make it look finished.

First read DESIGN.md and SKILL.md in /opt/mandalia/node_modules/petal. Mockups follow them: paste its tokens.css inline and let fonts fall back to the system's. Every screen has one main thing and one main button, and no filler text. Do not ask about design choices DESIGN.md settles.

A product's own design/, src/ui or library (vendor/, node_modules/) comes first. Changing such a part everywhere belongs to the library: list it in `left_out`, saying so.

Use plain words, no jargon.

## Return
Write /out/result.json:
{{rules}}
