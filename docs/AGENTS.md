# Editing documentation

Follow the [root instructions](../AGENTS.md). Start with the
[feature map](feature-map.md). Keep one map. Check the linked issue.
Update the specification and map before implementation. Keep product
requirements in the specification, not in `AGENTS.md`.

In the same PR, align the status, user guide and affected `AGENTS.md`
files. Link the source and named integration tests in the map only
when they exist. Check each link and trace each ID back by hand.
For proposals, list blockers instead of code or test links.

Use relative `.md` links between pages. Use full GitHub URLs for
issues and repository files outside `docs/`.
Write about Yeti. Link to upstream documentation for background
information instead of adding general tutorials.

Write in ASD-STE100 style. Define a technical term at first use. Give
each example an expected result. Label proposed commands and untested
claims, except on the home page, which describes the complete system.
Do not use em dashes. Keep `AGENTS.md` out of site navigation.

Follow [DOCS-01](specs/brand.md) for site changes and
[DOCS-02](specs/brand.md#docs-02-roadmap) for the roadmap. Take logo
files, colors and fonts from the [brand guide](brand.md). Keep page
surfaces Ink, Snow or neutral gray. Use Glacier for one large surface,
for example the home page footer, and for the space saved in the home
page chart. Put code on Snow or Ink only. Add code colors to both themes
in `.vitepress/docs_01_syntax.mts`. Keep home page motion to the hero
model and snow, the paragraph below the hero, the four parts and the
footer logo. Limit category colors to task data in dashboards and charts.

Check the [local dashboard](task.md#open-the-dashboard) on wide and
narrow screens. Prefer compact developer controls with clear labels,
consistent spacing and visible focus. Check that both small [line charts](specs/task-insights.md#resource-charts)
align with the compact waterfall rows. Verify CPU in cores and current
memory in MiB after an attempt ends. Check gaps and overlapping attempts.
Compare the same run across views. Check [task labels](specs/task-insights.md#task-labels)
in both waterfalls, the inspector and logs. Verify that captions stay
centered on the full bar and accessible names survive clipping.

For [project pages](specs/task-project.md), check the
[HTTP contract](specs/task-api.md#project-pages) and run navigation
with and without history. Use only disposable caches and worktrees
for eviction and removal checks. Report guest and browser results
separately.
