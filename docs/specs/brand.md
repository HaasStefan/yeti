# DOCS-01: Website brand

[Feature map](../feature-map.md) · Verified · [#16](https://github.com/HaasStefan/yeti/issues/16)

Keep the site about Yeti. Explain how to use it and which features are
available. Link to upstream documentation for background information.
Use the standard documentation layout.

Use the white Yeti in the header and README. Use its face for the
transparent tab icon. Use black, white and neutral gray for site text,
borders and surfaces. Keep page backgrounds neutral. Reserve light blue
for small foreground accents. Do not use color alone to show a selection
or link.

Only [Task dashboard](task-insights.md#run-dashboard) mockups and charts
can use other colors to distinguish task names or metadata categories.
Use the same color for each category in the waterfall and task graph.
Pair each color with a label or pattern.

## Manual checks

Build the site and open the local preview. Check both light and dark
themes on a phone and a desktop.

1. Check that the full mascot fits in the header and the face is clear
   in the browser tab.
2. Open the [command line](cli.md) page. Select the logo in the header.
   Expect to return to the home page.
3. Check the [feature map](../feature-map.md), code samples, navigation
   and search results. Expect neutral surfaces and readable text.
4. Compare the waterfall and [task graph](task-insights.md#graph-inspector).
   Check that each task has the same color in both views for the same
   grouping. Read both views in grayscale. Expect to identify each task.
5. Move the pointer over links and buttons. Use Tab to move between
   controls. Check for visible hover and focus indicators. If a check
   fails, correct the style or image and repeat the checks.

## DOCS-02: Roadmap

[Feature map](../feature-map.md) · Verified · [#21](https://github.com/HaasStefan/yeti/issues/21)

Link the [roadmap](../roadmap.md) from the top navigation and the sidebar. List Yeti
Worktrees first as the current project. List Yeti Containers, Yeti Task
and Yeti CI as proposals, in that order. Use unnumbered cards for
supporting work. Link each entry to its issue.

### Roadmap checks

Build the site. Open the roadmap from both menus. Follow each issue
and specification link. Check that the title matches the entry.
In both themes, check keyboard focus and confirm that the cards fit
on a desktop and stack on a phone.
