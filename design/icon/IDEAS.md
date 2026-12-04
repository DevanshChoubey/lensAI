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

---

# Round 2: the human SRE and their digital twin

The owner asked for icons that read as "a human SRE and their digital twin" rather than abstract
shapes. All six concepts below:

- use the raspberry tile;
- are hand-written SVGs on a 512 canvas, with a mono version;
- have renders in `renders/<slug>/`;
- appear on the separate sheet `contact-sheet-twin.png`.

To regenerate only this set, run `python3 -I design/icon/tools/render.py twin`. The round 1 sheet
is unchanged.

**No eye.** The round 2 brief suggested a "watching eye". I left it out on purpose: the original
brief bans eyes and lenses because of the commercial "Lens" trademark. A pulse line stands for the
watching instead.

**Common risk:** a head-and-shoulders bust is the stock "user / account" glyph. Each concept below
has to earn its difference through the twin element.

## R2-1. On call (`headset`)

- **Idea:** A solid human bust wearing a dark headset, the on-call engineer. Beside it is a
  heartbeat line: the twin is the pulse they watch.
- **Colours:** Raspberry tile, white bust, ink `#151A21` headset, `#F6B8D8` pulse.
- **Small sizes:**
  - The headset silhouette survives at 16 px on both strips, and it is the most "SRE" read of the
    set.
  - The pulse fades to a faint smudge at 16 px but is clear from 24 px up.
  - In the mono version at 16 px the headband merges with the head into one larger blob.
- **Risks:**
  - Close to Material Symbols' `support_agent` glyph and to many help-desk icons. Without the pulse
    it would read as "customer support".

## R2-2. Mirror (`mirror`)

- **Idea:** Two identical busts side by side. The human is solid; the digital twin is the same
  figure drawn only in outline. It is the most literal "person and their copy".
- **Colours:** Raspberry tile and white for both figures, so the difference is form, not colour.
- **Small sizes:** Good. The difference between solid and ring is visible at 16 px in colour and in
  mono.
- **Risks:**
  - Close to the stock "people / group / contacts" glyph (Material `group`, and the like). Nothing
    in it says "operations" until you notice that the second figure is hollow.

## R2-3. Pixel twin (`pixel`)

- **Idea:** As Mirror, but the twin is built from a grid of pixels, so "digital" is spelled out.
- **Colours:** Raspberry tile, white solid bust, white pixel tiles.
- **Small sizes:**
  - At 48 px and above the grid is clear.
  - At 24 and 16 px it blurs into a paler figure. It still reads as "solid person plus a lighter
    copy", but no longer as "pixels".
- **Risks:** The same "group" resemblance as Mirror. The pixel grid also echoes generic "AI
  avatar" art.

## R2-4. Split (`split`)

- **Idea:** One large bust split down the middle. The left half is a solid human; the right half is
  an outline with a circuit trace in the head and a pulse across the chest.
- **Colours:** Raspberry tile, white.
- **Small sizes:** Partly fails.
  - At 16 px the right half becomes noise, and the mono version is mush.
  - At 128 px the circuit trace inside the head can read as a "Θ" or a "no entry" bar.
  - It works only from about 48 px up.
- **Risks:** Half-human, half-circuit faces are a stock "AI / cyborg" cliché.

## R2-5. Twin + person (`twinhuman`)

- **Idea:** An evolution of round 1's Twin. The outlined tile is the digital twin. The solid dark
  tile in front now holds a white bust: the human who confirms.
- **Colours:** Raspberry tile, white outline, ink tile, white bust.
- **Small sizes:**
  - Partly fails. The tile pair survives at 16 px, but the person shrinks to a white dot.
  - The human element only reads from 32 px up.
- **Risks:**
  - It looks like a "contact card" or "switch user" glyph.
  - It also keeps the "duplicate" resemblance of the original Twin.

## R2-6. Reflection (`reflection`)

- **Idea:** The human stands above a line, with their twin mirrored below it in scan lines, like a
  reflection on glass.
- **Colours:** Raspberry tile, white figure and line, `#F6B8D8` striped reflection.
- **Small sizes:** Fails. The figure is too small in the frame, and at 16 px the whole glyph
  collapses into a thin vertical mark. Keep it only as an illustration or splash idea, not as an
  app icon.
- **Risks:** It looks like a keyhole or an hourglass at a glance.

## Round 2 ranking

1. **On call.** The only concept that says "SRE" rather than just "person". The headset holds at
   16 px, and the pulse carries the twin.
2. **Mirror.** The clearest "human and digital copy", and the most robust at 16 px in both colour
   and mono.
3. **Pixel twin.** The most explicit "digital", but its point disappears below 32 px.

**Recommendation:** Merge the first two. Use the On call figure solid, with its outline copy beside
it in place of the pulse, or with the pulse inside the outline copy. The headset makes it an SRE,
the hollow copy makes it a twin, and neither depends on the product name.

Before choosing, check it against Material `support_agent` and `group` side by side. Drop Split,
Twin + person and Reflection as app icons; they fail at small sizes as noted above.

---

# Final round: On call + Mirror

The owner chose to combine two round 2 concepts:

- the human SRE as a solid figure wearing a headset;
- beside them, an outline copy that stands for the digital twin.

The pulse line is kept only where it survives.

This round has four variants, each with a mono version. The sheet is `contact-sheet-final.png`; to
regenerate it, run `python3 -I design/icon/tools/render.py final`.

Each variant also has hand-simplified 16/24 px files: `<slug>-small.svg` and
`<slug>-small-mono.svg`. `render.py` uses them for the 16 and 24 px renders. They drop the
microphone, the pulse and the twin's headset, use heavier strokes, and make both figures larger in
the frame. In mono at small sizes the headband merges into the head, which gives one silhouette
with a band. An earlier attempt cut a gap between band and head, but that gap chopped the head into
noise at 16 px, so it was removed.

Colours in every variant:

| Element | Colour |
| --- | --- |
| Tile | Raspberry |
| Human | White |
| Headset | Ink `#151A21` |
| Twin outline | White |
| Pulse | `#F6B8D8` |

## Variants

| Variant | Layout | At 16/24 px |
| --- | --- | --- |
| A. Side by side (`sre-side`) | The human stands beside the twin with no overlap. The twin has no headset, and the pulse is inside its chest. | Reads as two figures, but the twin is smaller and lighter than the human. The pulse appears only at 48 px and up. |
| B. Overlap (`sre-overlap`) | The twin stands just behind and up-right of the human, cut out by a gap in the tile colour. The twin has no headset, and there is no pulse. | The best small-size read: a solid figure in front and a ring figure behind. It holds in mono too. |
| C. Pair (`sre-pair`) | Both wear headsets, with the twin's drawn in outline, and the pulse sits between them. | Shares A's small version. At 48 px and above, the twin's outline headset looks like radio waves. The figures are the smallest of the four, so the pulse crowds them. |
| D. Heavy overlap (`sre-heavy`) | Like B, but the twin's outline is thicker (34 units), it wears a matching outline headset, and the pulse is inside its head. | Shares B's small version. The pulse and the twin's headset show at 48 px and up, faintly at 32 px. |

What survives at 16 px in all four:

- solid versus outline, so you can tell the human from the twin;
- the headset band as a dark arc over the human's head (in colour).

The pulse does not survive at 16 px in any variant. It is a detail for 32 px and up.

## Risks

- **Material `supervisor_account`.** A large figure in front with a smaller one behind and to the
  right is close to this glyph, and it is the same layout as B and D. The differences:
  - our rear figure is the same size, drawn hollow and not solid;
  - the front figure wears a headset;
  - D's twin carries a pulse.

  Compare them side by side before adopting either.
- **Material `support_agent`.** That is a single figure with a headset. Every variant here has two
  figures, and the hollow twin is the distinguishing element. Without the twin, any of these would
  collapse into `support_agent`.
- **Stock "people" glyphs.** These are two solid figures side by side, like A and C with the
  outline filled in. A and C rely entirely on the hollow twin to look different from them.
- **No trademark search.** I could not run one, so none of this is cleared.

## Pick

**D. Heavy overlap** for 32 px and up, with **B's simplified version** for 16 and 24 px. The
`sre-heavy-small` files already contain B's simplified version.

- The overlap gives one compact, ownable silhouette instead of two separate people. That moves it
  furthest from the stock "people" glyphs.
- At large sizes the twin wearing the same headset, with a pulse in its head, makes the story
  explicit: the SRE and their digital twin, both on call.
- At small sizes it reduces cleanly to "solid person in front, hollow person behind".

**Runner-up:** B. It is plainer and slightly more robust, but closer to `supervisor_account`.

**Next steps:**

- Hint the 16 px version by hand, snapping the twin's ring to whole pixels.
- Try one version where the twin is offset to the left instead of the right. That would move it
  further from `supervisor_account`.

## Kubernetes round (2026-12-05)

The headset pair said "SRE" but nothing about Kubernetes, so the owner asked for a more Kubernetes-focused
icon, then for a lens with Kubernetes inside it. Eight options were drawn in blue and raspberry. The owner chose
the blue one with a helm inside an open lens. The earlier final design stays in `concepts/sre-heavy.svg`.
