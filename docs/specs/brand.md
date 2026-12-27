# DOCS-01: Website brand

[Feature map](../feature-map.md) · Implemented · [#16](https://github.com/HaasStefan/yeti/issues/16)

Keep the site about Yeti. Explain how to use it and which features are
available. Link to upstream documentation for background information.
Use the standard documentation layout for all pages except the home page.

Follow the [brand guide](../brand.md) for logo files, colors, fonts and
code colors. The mark is a letter Y with two cuts below each arm. It
also shows a Git fork. The mark has no face.

- Use the logo in the header and README. Use Ink on light surfaces and
  Snow on dark surfaces. Use the small mark for the tab icon.
- Use Host Grotesk for text and Commit Mono for code. Serve both fonts
  from the site. Do not request fonts from another host.
- Use Ink, Snow and neutral gray for text, borders and surfaces. Use
  Glacier for buttons under the pointer, for the space saved in the home
  page chart and for one large surface, for example the home page footer.
  Do not use Glacier for text on a light surface.
- Use the `yeti-light` and `yeti-dark` code themes. Use the same color for
  the same role in both. Put code on Snow in the light theme and on Ink in
  the dark theme. Keep a contrast ratio of at least 4.5:1.
- Do not use color alone to show a selection or link.

## Home page

Present Yeti as an engineering system for agents, not only as a worktree
tool. On the [home page](../index.md), show these sections in this order:

1. The headline and the mark as a 3D model.
2. One paragraph that says what Yeti brings together.
3. Worktrees, Containers, Task and CI.
4. The disk space that Yeti saves, as a bar chart of the
   [measured disk use](storage.md#measured-disk-use). Draw all bars to one
   scale. Include the result for one worktree, where Yeti uses more disk
   than Git.
5. Two commands with their real one-line replies.
6. The opinions of Yeti: the task graph is the heart of the build, missing
   dependencies fail the build, work that passes on a dev machine also
   passes in CI and no build runs twice.
7. A footer with the logo and links to the guides.

Describe the complete system in the present tense. Do not show progress,
status or plans on this page. Keep them in the [roadmap](../roadmap.md)
and the [feature map](../feature-map.md).

Show the 3D model only in the first section. Keep it clear of the
headline and keep both buttons on the first screen. Turn it when the reader
scrolls, not when the pointer moves. Keep the snow slow and sparse and draw
each flake as a small six-armed crystal. Do not animate the text in this
section.
Let scroll highlight the words in section 2 and the parts in section 3.
Raise the letters of the footer logo as the reader reaches it. Keep the
other sections still.

If the reader asks for reduced motion, show all text at full contrast and
do not move the model. If WebGL is not available, show the flat mark.
The page must be readable without JavaScript.

## Missing page

For an unknown address, show the number 404 frozen in a block of ice.
Use a separate image for each theme. Below it, say that the page was not
found and link to the home page and the user guide.

## Task data

In the [Task dashboard](task-insights.md#filters-and-colors), reserve
task colors for the declared `kind`. Keep each kind consistent across
views and runs. Use neutral accents for missing kinds and solid very
light gray for replay. Identify failures and retries without changing
the task color. [Resource charts](task-insights.md#resource-charts)
use a separate scale for each measurement.

## Manual checks

Build the site and open the local preview. Check both light and dark
themes on a phone and a desktop.

1. Check that the logo is clear in the header and the small mark is clear
   in the browser tab. Change the theme. Expect the logo to change color.
2. Open the [command line](cli.md) page. Select the logo in the header.
   Expect to return to the home page.
3. Open the home page and scroll to the end. Expect the model to turn and
   to stay fully in view. Expect no horizontal page scroll on a phone.
   Compare each disk value with the [measured disk
   use](storage.md#measured-disk-use). Repeat with reduced motion,
   without WebGL and without JavaScript. Expect to read all text.
4. Open the [brand guide](../brand.md). Download each file and the ZIP.
   Select each code tab. Expect the colors in the table.
5. Open an address that does not exist, for example `/yeti/missing`.
   Expect the frozen 404 image that matches the theme. Select each link.
6. Check the [feature map](../feature-map.md), code samples, navigation
   and search results. Expect neutral surfaces and readable text.
7. Open the [local dashboard](../task.md#open-the-dashboard) on wide and
   narrow screens. Check task kinds in both waterfalls, the inspector
   and **Dependencies**. Expect consistent colors and readable outcomes
   in grayscale. Check the [task labels](task-insights.md#task-labels)
   and fixed charts with a long list in both themes.
8. Move the pointer over links and buttons. Use Tab to move between
   controls. Check for visible hover and focus indicators. If a check
   fails, correct the style or image and repeat the checks.

## DOCS-02: Roadmap

[Feature map](../feature-map.md) · Verified · [#21](https://github.com/HaasStefan/yeti/issues/21)

Link the [roadmap](../roadmap.md) from the top navigation and the sidebar.
List Worktrees, Containers, Task and CI in that order. Match each
status to the [feature map](../feature-map.md). Use unnumbered cards for
supporting work. Link each entry to its issue.

### Roadmap checks

Build the site. Open the roadmap from both menus. Follow each issue
and specification link. Check that the title matches the entry.
In both themes, check keyboard focus and confirm that the cards fit
on a desktop and stack on a phone.
