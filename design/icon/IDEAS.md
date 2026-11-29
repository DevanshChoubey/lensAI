# App icon concepts

Eight concepts for the desktop app. None of them depends on the working name, which is likely to
change. Each one is a hand-written SVG in `concepts/` on a 512 x 512 canvas. Every concept shares
the same rounded-square base (480 px, radius 112, with a 12 px inner rim) so the concepts differ
only in the glyph. Each also has a one-colour version, `<slug>-mono.svg`: a single `currentColor`
fill with the glyph knocked out through a mask, with no opacity tricks. None of the SVGs uses text,
fonts or images.

The colours come from `design/mock/index.html`:

| Token | Light | Dark |
| --- | --- | --- |
| Accent | `#B0236C` (raspberry) | `#F27AB9` (pink) |
| Ink | `#0F1419` | - |
| ok | - | `#5CCB98` |
| warn | - | `#E9AE57` |

The raspberry tiles use a gradient from `#C42C7B` to `#9C1D5F` with a `#E0569C` rim. The ink tiles
are `#151A21` with a `#4A5562` rim, so they keep an edge on dark desktops.

## Files

- `renders/<slug>/`: PNGs at 512, 128, 48, 32, 24 and 16 px, rendered natively at each size by
  headless Chrome, not scaled down. For each size there is a colour render, a mono render in
  `#0F1419`, and a mono render in white (`-mono-white-`).
- `contact-sheet.png`: every concept at every size, on a light strip and a dark strip. The 512
  render is shown at half size.
- `tools/render.py`: regenerates all the PNGs and the sheet with
  `python3 -I design/icon/tools/render.py`. It needs `google-chrome` and Pillow.

I judged the small sizes from 8x nearest-neighbour zooms of the 16 and 24 px renders, not from the
sheet.

**Dropped:** "Accounted for" was a 3 x 3 grid of pods with one slot left unknown. At 16 px it
became a 3 x 3 dot grid, which reads as the app-launcher ("show applications") glyph on GNOME and
Android.

**Trademark caveat:** I could not run a trademark search. The resemblances listed below are only
the ones I noticed. None of these concepts has been cleared.

---

## 1. Twin (`twin`)

- **Idea:** An outlined tile (the cluster as it is) with a solid tile overlapping it (the SRE twin
  that watches it and proposes changes). The outline and solid pair also stands for the product's
  split between what is known and what is only proposed.
- **Colours:** Ink tile `#151A21`, white outline, pink `#F27AB9` solid tile, with a gap cut in the
  tile colour.
- **Small sizes:** Clear at 24 px and above. At 16 px it still reads as "two overlapping squares,
  one hollow", because of a 48-unit stroke and a 32-unit gap. The pink is what carries it.
- **Risks:**
  - It is close to the generic "copy / duplicate" UI glyph, so in a toolbar it could be mistaken
    for one.
  - The ink tile is low contrast on dark desktops; the rim helps but does not fully solve it.
  - I noticed no resemblance to a Kubernetes tool.

## 2. Confirm (`confirm`)

- **Idea:** A check mark. The short stroke is pale (the proposal) and the long stroke is white
  (the human's confirmation): AI proposes, the human confirms.
- **Colours:** Raspberry tile, white long stroke, `#F6B8D8` short stroke. The mono version is a
  plain check.
- **Small sizes:** The best of the set. It is crisp at 16 px on both strips. The two-tone detail
  disappears below 32 px, but the check survives.
- **Risks:**
  - A check on a coloured rounded square is the to-do app archetype (Microsoft To Do, TickTick and
    many others). It is the weakest at saying "Kubernetes" and the hardest to own.
  - It could suggest "task manager".

## 3. Bridge (`bridge`)

- **Idea:** Two workloads and the single edge between them: the smallest honest topology. The
  edge is pale because it is a relationship, not an object.
- **Colours:** Raspberry tile, white tiles, `#F6B8D8` elbow edge.
- **Small sizes:** Good. At 16 px the two blocks and the elbow stay separate.
- **Risks:**
  - The generic flowchart / "workflow" glyph; similar marks exist in diagramming and automation
    tools.
  - Two squares joined on the diagonal could read as "link" or "connect".

## 4. Honest bars (`bars`)

- **Idea:** Two measured values and a third the app could not read. The third is drawn as an empty
  outline instead of a guess: unknown is shown as unknown.
- **Colours:** Ink tile; one white bar, one pink bar, and a white outline bar.
- **Small sizes:** Fine to 24 px. At 16 px the hollow bar becomes a lighter bar, so the "unknown"
  meaning is lost, but the silhouette holds.
- **Risks:**
  - The analytics / chart archetype (Google Analytics uses rising bars, and many dashboards do).
  - It suggests "metrics tool", which covers only part of the product.

## 5. Context tab (`tab`)

- **Idea:** A dark sheet with its cluster's colour down the edge. This is the mock's rule that the
  context colour marks every tab and every confirmation, so you always know which cluster you are
  acting on.
- **Colours:** Light tile `#F5F6F8` with a `#C9D0D9` rim, an ink sheet, a raspberry `#B0236C`
  stripe, and white and `#AEB6C1` lines.
- **Small sizes:** The only light-based concept; it stands out on dark desktops. At 16 px the
  lines merge, leaving "raspberry bar plus dark block". The mono version keeps the stripe as a
  separate block.
- **Risks:**
  - A magenta bar beside horizontal bars is close to Elementor's mark (a magenta disc with a bar
    and lines). This is the closest resemblance I noticed in the set.
  - It could also read as a notebook or document icon.
  - On light desktops the near-white tile depends on its rim.

## 6. Prompt (`prompt`)

- **Idea:** A command-line chevron with an accent cursor waiting for the human. It stands for the
  terminals, the keyboard-first UI and the operator in control.
- **Colours:** Ink tile, white chevron, pink cursor.
- **Small sizes:** Very legible at 16 px.
- **Risks:**
  - `>_` is the generic terminal icon (GNOME Terminal, Windows Terminal, PowerShell, many others).
    It is not ownable, and users will take the app for a terminal emulator.

## 7. Live rows (`rows`)

- **Idea:** A live list of cluster objects, each with its own status dot (ok, selected, warn).
  Lists are most of the product.
- **Colours:** Ink tile, white and pink bars, and status dots in `#5CCB98`, `#F27AB9` and
  `#E9AE57`.
- **Small sizes:** At 16 px the dots shrink to single pixels; it reads as "a list", but the
  status colours are gone.
- **Risks:**
  - The generic list glyph, close to Apple Reminders (coloured dots with lines) and to hamburger
    menus.
  - Weak as an identity.

## 8. Off by default (`switch`)

- **Idea:** A toggle in the off position: "may act alone" ships switched off, and only the human
  flips it.
- **Colours:** Ink tile, white pill outline, pink knob.
- **Small sizes:** Readable to 24 px. At 16 px it is a thin pill with a pink dot, the weakest of
  the eight.
- **Risks:**
  - The generic settings-toggle glyph.
  - "Off" could read as "disabled" or "broken".

---

## Ranking

1. **Twin.** The most product-specific (the SRE twin) and the most ownable. The outline and solid
   pair carries both values: known versus unknown, and proposed versus confirmed. It survives at
   16 px.
2. **Confirm.** The clearest statement of "the human confirms", and the best small-size
   performance. It is held back by looking like a to-do app.
3. **Bridge.** Says "cluster topology" without borrowing any Kubernetes imagery, and reads well at
   16 px.

**Recommendation:** Take Twin forward.

- Try it on the raspberry base of Confirm and Bridge, with a white outline and a pale-pink solid
  tile. That fixes the ink tile's low contrast on dark desktops and makes the brand colour the
  first thing seen in a dock.
- Keep the ink version as the dark-theme or alternate icon.
- Draw a hinted 16 px variant by hand, with the gap snapped to whole pixels.
- Run a proper trademark search before adopting anything.

## Wordmark directions

The wordmark is separate from the icon. These are typeface styles only; no fonts are included.

1. **Geometric grotesk, lowercase, medium weight, slightly tight tracking.** In the family of the
   UI face (Geist), so the wordmark and the app feel like one thing. No ligatures or swashes.
2. **Monospace lowercase with a raspberry block cursor after the last letter.** It pairs with Prompt
   or Twin and says "operator tool". Keep the cursor static in print.
3. **Humanist sans, sentence case, semibold, open apertures.** Calmer and friendlier, for a project
   that wants to read as trustworthy rather than hacker-ish. Set it in ink, with the accent used
   only in the icon.
