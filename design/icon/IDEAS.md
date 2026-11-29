# App icon concepts

Six concepts for the desktop app. None of them depends on the working name, which is likely to
change. Each one is a hand-written SVG in `concepts/` on a 512 x 512 canvas, built on the same
rounded-square base (480 px, radius 112), so the concepts differ only in the glyph. Each also has a
one-colour version, `<slug>-mono.svg`: a single `currentColor` fill with the glyph knocked out
through a mask, with no opacity tricks. None of the SVGs uses text, fonts or images.

## Colours

The colours come from `design/mock/index.html`:

| Token | Value | Role in the icons |
| --- | --- | --- |
| Accent (light theme) | `#B0236C` (raspberry) | Base colour |
| Accent (dark theme) | `#F27AB9` (pink) | Highlights |
| Ink | `#0F1419` / `#151A21` | Dark shapes |

Every tile is raspberry, using a gradient from `#C42C7B` to `#9C1D5F`. That is a mid-value colour,
so it holds against both a light desktop (`#F2F3F5`) and a dark one (`#181A1E`). Four concepts
add a `#E0569C` rim. Two put an ink panel inside a raspberry frame 40 units wide.

## Files

- `renders/<slug>/`: PNGs at 512, 128, 48, 32, 24 and 16 px, rendered natively at each size by
  headless Chrome, not scaled down. For each size there is a colour render, a mono render in
  `#0F1419`, and a mono render in white (`-mono-white-`).
- `contact-sheet.png`: every concept at every size, plus mono at 32 and 16 px, on a light strip and
  a dark strip. The 512 render is shown at half size.
- `tools/render.py`: regenerates all the PNGs and the sheet with
  `python3 -I design/icon/tools/render.py`. It needs `google-chrome` and Pillow.

I judged the small sizes from 8x nearest-neighbour zooms of the 16 and 24 px renders, colour and
mono, on both strips.

## Dropped after review

| Concept | What it was | Why it was dropped |
| --- | --- | --- |
| Accounted for | A 3 x 3 pod grid with one unknown slot | At 16 px it became the app-launcher dot grid used by GNOME and Android. |
| Live rows | Status dots and list bars | Generic, and close to Apple Reminders. On a dark tile it vanished on dark desktops, and its status colours clash on raspberry. |
| Off by default | A toggle in the off position | At 16 px the knob fused with the pill in the mono version. It is also the generic settings glyph. |

An earlier round put four of the remaining concepts on an ink tile and one on a near-white tile.
At 16 to 32 px those tiles disappeared into dark and light desktops respectively, leaving a bare
glyph, so all six now use a raspberry tile or a raspberry frame.

**Trademark caveat:** I could not run a trademark search. The resemblances listed below are only
the ones I noticed. None of these concepts has been cleared.

---

## 1. Twin (`twin`)

- **Idea:** An outlined tile (the cluster as it is) with a solid tile overlapping it (the SRE twin
  that watches it and proposes changes). The outline and solid pair also stands for the product's
  rule that known and unknown, or proposed and confirmed, always look different.
- **Colours:** Raspberry tile, white outline, ink `#151A21` solid tile. A gap in the tile colour
  separates the two shapes.
- **Small sizes:**
  - At 16 px both strips show "a hollow square behind a dark square". The 48-unit stroke and
    32-unit gap are each at least 1 px.
  - The mono version holds at 16 px.
  - The ink square is the weakest element at 16 px. It reads, but with less punch than a white
    shape would have.
- **Risks:**
  - It is close to the generic "copy / duplicate" UI glyph, so it could be mistaken for a toolbar
    button.
  - I noticed no resemblance to a Kubernetes tool.

## 2. Confirm (`confirm`)

- **Idea:** A check mark. The short stroke is pale (the proposal) and the long stroke is white
  (the human's confirmation): AI proposes, the human confirms.
- **Colours:** Raspberry tile, white long stroke, `#F6B8D8` short stroke. The mono version is a
  plain check.
- **Small sizes:** The crispest of the set. It is clear at 16 px on both strips, in colour and in
  mono. The two-tone detail disappears below about 32 px.
- **Risks:**
  - A check on a coloured rounded square is the to-do app archetype (Microsoft To Do, TickTick and
    many others). It is the weakest at saying "clusters", the hardest to own, and could suggest
    "task manager".

## 3. Bridge (`bridge`)

- **Idea:** Two workloads and the single edge between them: the smallest honest topology. The
  edge is pale because it is a relationship, not an object.
- **Colours:** Raspberry tile, white blocks, `#F6B8D8` elbow edge.
- **Small sizes:** Good. At 16 px the two blocks and the elbow stay separate on both strips. In the
  mono version the elbow is thin but present.
- **Risks:**
  - The generic flowchart / "workflow" glyph, which is common in diagramming and automation tools.
  - It can read as "link".

## 4. Honest bars (`bars`)

- **Idea:** Two measured values and a third the app could not read. The third is drawn as an empty
  outline instead of a guess: unknown is shown as unknown.
- **Colours:** Ink panel in a raspberry frame; one white bar, one pink `#F27AB9` bar, and a white
  outline bar.
- **Small sizes:** The frame keeps the silhouette on both strips. At 16 px the hollow bar turns
  into a lighter bar, so the "unknown" meaning only survives from 24 px up.
- **Risks:**
  - The analytics / chart archetype (Google Analytics and many dashboards). It suggests "metrics
    tool", which covers only part of the product.

## 5. Prompt (`prompt`)

- **Idea:** A command-line chevron with an accent cursor waiting for the human. It stands for the
  terminals, the keyboard-first UI and the operator in control.
- **Colours:** Ink panel in a raspberry frame; white chevron, pink cursor.
- **Small sizes:** Very legible at 16 px on both strips. The raspberry frame is what keeps the tile
  edge on dark desktops.
- **Risks:**
  - `>_` is the generic terminal icon (GNOME Terminal, Windows Terminal, PowerShell and others). It
    is not ownable, and users may take the app for a terminal emulator.

## 6. Context tab (`tab`)

- **Idea:** A white sheet with a dark band down its edge. In the app, the context colour marks every
  tab and confirmation, so you always know which cluster you are acting on; the band is that
  colour.
- **Colours:** Raspberry tile, white sheet, ink band, and `#B0236C` and `#E58DBB` lines.
- **Small sizes:** At 16 px the lines merge, leaving "a dark band plus a white block". That still
  reads on both strips. The mono version at 16 px is the busiest of the set.
- **Risks:**
  - A vertical bar beside horizontal bars in a magenta field is close to Elementor's mark. This is
    the closest resemblance I noticed in the set.
  - It can also read as a document or notebook icon.

---

## Ranking

1. **Twin.** The most product-specific (the SRE twin) and the most ownable. The outline and solid
   pair carries the core values: known versus unknown, and proposed versus confirmed. It holds at
   16 px on both desktops and in mono.
2. **Confirm.** The clearest statement of "the human confirms", and the best small-size result. It
   is held back by looking like a to-do app.
3. **Bridge.** Says "topology" without borrowing any Kubernetes imagery, and reads well at 16 px.

**Recommendation:** Take Twin forward.

- Draw a hinted 16 px and 24 px variant by hand, with the gap and stroke snapped to whole pixels.
- Test a white solid tile against the ink one at 16 px.
- Keep Confirm's two-tone check as an in-app motif for the confirmation dialog rather than as the
  app icon.
- Run a trademark search before adopting anything.

## Wordmark directions

The wordmark is separate from the icon. These are typeface styles only; no fonts are included.

1. **Geometric grotesk, lowercase, medium weight, slightly tight tracking.** In the family of the
   UI face (Geist), so the wordmark and the app feel like one thing. No ligatures or swashes.
2. **Monospace lowercase with a raspberry block cursor after the last letter.** It pairs with Twin
   or Prompt and says "operator tool". Keep the cursor static in print.
3. **Humanist sans, sentence case, semibold, open apertures.** Calmer and friendlier, for a project
   that wants to read as trustworthy rather than hacker-ish. Set it in ink, with the accent used
   only in the icon.
