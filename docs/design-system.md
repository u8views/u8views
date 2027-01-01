# The u8views design system

The rules for the whole front end: public pages, admin, new pages. When a rule here and the code disagree, fix the one that is wrong and tell
the owner.

**The live catalog: `/styleguide`** (public, `noindex`) shows every component in the current theme. The test `tests/styleguide_api.rs` requires that
every `.c-*` class of the styles is shown there and that the page uses no class the styles do not have: the catalog cannot fall behind the CSS.

## 1. Principles

1. **The identity stays.** A lavender background, white cards with a radius of 16, almost black text with a blue tint, the accent `#0057ff`, black
   buttons, a flat style (almost no shadows), Inter, Ukrainian symbols. Improvements (focus, states, contrast, small screens) do not change how
   it is recognized.
2. **A token, not a value.** Colors, spacing, radius, font size, shadow, z-index and duration come from the tokens. When one is missing, add a token
   (see "Changing the system"), not a number in a component.
3. **A component, not a copy.** Look into the catalog (section 4) before you write CSS. Two similar things are one component with variants.
4. **Always both themes.** Light, dark and system. A new color has both values and a contrast of at least WCAG AA (4.5:1 for text).
5. **Mobile first for new code** (`min-width`); the smallest width that is checked is 375 px.
6. **Accessibility.** A visible `:focus-visible` (global), `aria-current` on the active item of a navigation, a `disabled` state, never color alone
   to carry a meaning, `prefers-reduced-motion` (global).
7. **No inline styles and scripts** (CSP), **no hard-coded text** (all of it in `src/text.rs`).

## 2. Tokens

The files: `frontend/css/themes.css` (the palette and the themes), `frontend/css/tokens.css` (the scales). The order in the cascade: `fonts`, `themes`,
`tokens`, then the rest.

### 2.1 Color roles (the only colors to use)

| Token | For | Light / dark |
|---|---|---|
| `--color-bg-page` | background of the page | `#f2f2f8` / `#0d0d14` |
| `--color-bg-surface` | card, header, table | `#ffffff` / `#17171f` |
| `--color-bg-inset` | input, code, a diff inside a card | `#f6f8fa` / `#1b1b25` |
| `--color-bg-hover` | hover of a row or a light button | `#f3f5f8` / `#22222e` |
| `--color-text` | main text | `#020111` / `#ececf3` |
| `--color-text-muted` | secondary text, labels | `#575d65` / `#a3a8b3` |
| `--color-text-subtle` | the faintest text (subtitles of sections) | `#6b6a77` / `#9a9fae` |
| `--color-text-on-action` | text on `--color-action` and `-solid` | `#ffffff` |
| `--color-border` | border, divider | `#dddce4` / `#2b2b38` |
| `--color-accent` | links, the active item, accent | `#0057ff` / `#8da0ff` |
| `--color-accent-soft` | light accent: the ring around the current step of the guide | `#6d96ff` |
| `--color-counter-value-bg` | the blue of the brand: behind the number of a counter on the site and in the badge, and in the logo; white text on it is readable (4.7:1) | `#3d6be5` |
| `--color-action`, `-hover`, `-active` | the black main button | `#13161b`, `#242b33`, `#0b0d10` |
| `--color-focus` | focus ring | as `--color-accent` |

Statuses (messages, badges, fields with an error), each in three variants: `--color-{danger|success|warning|info}` (text, icon), `-bg` (fill), `-bd`
(border). Apart from them `--color-danger-solid`: the fill of a dangerous button with white text, the same in both themes. The values are in
`themes.css`.

### 2.2 Scales

| Axis | Tokens (px) | When |
|---|---|---|
| Spacing | `--space-1..9` = 4, 8, 12, 16, 24, 32, 40, 64, 104 | padding, margin, gap; 4–24 inside a component, 40–104 between sections |
| Radius | `--radius-sm/md/lg/pill` = 4, 8, 16, 999 | field, button, badge: `md`; card, panel: `lg`; chip, counter: `pill`; `sm` for small things; avatar: `50%` |
| Font size | `--font-size-xs..5xl` = 12, 14, 16, 18, 22, 24, 32, 40, 48 | page text 18 (`lg`), dense interface (tables, admin) 14–16 |
| Weight | `--font-weight-regular/medium/semibold` = 400/500/600 | headings 500–600, emphasis 600; there are no others |
| Line height | `--line-height-tight/normal/relaxed` = 120/140/160% | headings tight, text normal, long paragraphs relaxed |
| Fonts | `--font-sans` (Inter), `--font-mono` | monospace for code, URLs, diffs |
| Blur | `--blur-lock` = 5px | only `c-copy--locked`: the placeholder of the badge code for a guest |
| Shadows | `--shadow-1` (header), `--shadow-2` (menu, modal) | other surfaces are set apart by color and border, not by a shadow |
| Layers | `--z-header` 10, `--z-menu` 20, `--z-modal` 30 | no other `z-index` |
| Motion | `--duration-fast` 150ms, `--duration-base` 300ms | hover and focus fast, opening a panel base |
| Containers | `--container-public` 1216, `--container-admin` 1440, `--container-prose` 760 | width of the content |

Breakpoints (variables do not work in `@media`, so they are numbers): **480 / 767 / 991 / 1279**. New code uses `@media (min-width: 768px)` and so on
(mobile is the default). Do not invent others.

Heading of a page (h1): 48 on a desktop, 32 on a phone; of a section (h2): 32 / 24; of a card (h3): 22; of a call to action (`c-callout__title`):
40 / 24. Not 44.

## 3. Rules

- Forbidden in `frontend/css` outside `themes.css` and `tokens.css`: hex colors and `rgba()`. `just fe-check`
  (part of `just verify`) checks it.
- Forbidden: fractions of a pixel (`8.575px`), `!important` (the only exception: `prefers-reduced-motion` in `tokens.css`), a number as `z-index`,
  arbitrary radii.
- A color names a role, not a look: `--color-danger` for an error, not "red". There is no decorative color without a role.
- Every interactive element has its states: hover, `:focus-visible` (global, do not turn `outline` off), `:disabled` / `[aria-disabled]`, active.
- Icons: dark SVGs are inverted in the dark theme with `filter: var(--icon-filter)`; new icons use `currentColor`.
- Text of the interface: only `src/text.rs`. The exceptions: the template of `/styleguide` (documentation for developers) and the long text of
  `guide.html`.
- askama macros: `{% import "components/ui.html" as ui %}` right after `{% extends %}`, called as `{{ ui::badge("success", label) }}` (not
  `{% call %}`, not inside a block). The text is an argument. Classes and attributes for JS have the prefix `js-`; JS only extends markup that
  works without it.

## 4. Components

The prefix is `c-`, with BEM: `c-button`, `c-button--danger`, `c-card__title`. Every component is described here and lives in
`frontend/css/components/`; the markup of the complex ones is in the macros of `templates/components/ui.html` (`badge`, `alert`, `stat` and others),
the rest is written with classes. **All of them are on `/styleguide`.**

| Component | Variants and states |
|---|---|
| Button | primary (black), secondary (white with a border), danger, ghost/link; sm/md/lg; hover, focus-visible, disabled, loading |
| Field | input, textarea, select, readonly-copy (monospace), label, hint, error |
| Card | basic, `--flush`, `--roomy` (one big thing: a chart), `--interactive`; Stat (number, label, change) |
| Table | density, numbers on the right, as wide as the text (`--fit`), hover, empty state, scroll wrapper |
| Tabs, Pager | `aria-current`, a counter in a tab |
| Badge | neutral / success / warning / danger / info |
| Alert | info / success / warning / danger |
| Code / Diff | code block, added / removed lines |
| Page header, Section | h1, description, actions; h2 |
| Menu, Avatar | the profile menu on `<details>` (no JS), avatar 24/48/128 |
| Chart | SVG made by the server (`src/chart.rs`) in `c-chart-box`: `c-chart`, `c-chart__line/area/bar/grid/label…`, the heatmap `c-chart__cell--1…4` (weekday × hour); the colors `--color-chart-series` and `--color-chart-fill`; on a narrow screen it scrolls from the newest day. Under a chart of real data: `c-chart-data`, a `<details>` with the same numbers as a table (macros `ui::chart_table`, `ui::heatmap_table`), because hover text is for a mouse only |
| Callout, Banner | a call to action (dark by default, `--surface` is white; on the dark one the button is secondary); a banner with a picture, text and an action (the charity block) |
| Link, Steps | `c-link` (`--muted`); a numbered list of actions `c-steps` / `c-steps__item` |
| Appbar | the top bar of the admin (logo, links, theme, menu); on narrow screens the links go below the logo |
| Layout primitives | `c-container` (`--admin`, `--prose`), `c-measure` (length of a line of text), `c-stack`, `c-cluster` (`--between`, `--nowrap`: one line in a table cell), `c-visually-hidden`; `c-page` (the sections of a public page: 40 on a phone, 104 from 768 px) |
| Counter | `c-counters` > `c-counter` (`__label` black, `__value` blue, as on the badge); `--lg` for the big example; the macro `ui::counter` |
| Icon link | `c-iconlink`: a link with a 16 px icon and text that ends with an ellipsis (the address of a profile) |
| Profile, User list | `c-profile` (photo, name with two links, counters); `c-userlist` (history of registrations: rows on a phone, one grid of columns from 992 px; long numbers wrap) |
| Hero | `c-hero`: the dark block of the home page (heading, text, one secondary button, below it `c-hero__note`, a reassuring line); `c-button__icon`, `c-button--compact` (only the icon up to 480 px) |
| Copy | `c-copy`: heading, snippet and copy button; the hooks `js-code-for-copy`, `js-copy-code-button`, `js-copy-code-check`, `js-copy-code-done`, the state `is-copied`; `js-copy-status` in `base.html` says it to a screen reader; `c-copy--compact` + `c-copy__text--pre` (macro `ui::snippet_box`): text of several lines with its line breaks; `c-copy--locked` (macro `ui::locked_copy_box`): a blurred placeholder instead of the code for a guest (`--blur-lock`), the text has `aria-hidden` |
| Footer | `c-footer`: the dark footer of the site (logo, map, links, support cards, copyright) |
| Columns | `c-columns`: two columns from 768 px, one below; `c-columns--3`: three columns from 768 px |
| Guide, Mock (`c-gh`) | `c-guide`: instructions (heading; `c-guide__step` with the states `is-done` (+ `is-compact`: a finished step folded to its heading) and `is-current` (the step the user is at: an accent ring on the marker and an accent heading), line, `__panel`, `__panel--locked` + `__lock` for a guest: a sign-in button over blurred code); `c-guide__action` (the sign-in button in a guest's step) and `c-guide__more` (a native `<details>` with longer help under the last step: `__more-toggle`, `__more-body`, `__help-title`); `c-section__head` + `c-section__text`: the heading of a section with a line below; `c-gh` (pictures of GitHub pages; `--color-gh-*` in `themes.css`, the same in both themes) |
| Danger | `c-danger`: a native `<details>` at the bottom of a page for something that cannot be undone (`__toggle`, `__body` on red, `__text`); the action itself is a `c-button--danger` to a page that asks to confirm |
| Modal | **not made** until the first need (a native `<dialog>` + a `js-` class) |

Rules of a component: one file each; only tokens; it does not know the page (no selectors like `.admin .c-button`); a variant is a modifier
`--name`; a state is an attribute (`[disabled]`, `[aria-current]`) or an `is-` class; sizes only from the scale.

## 5. Layout of pages

**Public pages** (example: `/stats`): `base.html`, inside it `<div class="c-page">` with the sections: a `c-banner` when needed, a section
`c-stack c-stack--lg` (`c-page-header` with the h1 and a `c-card c-card--roomy` with the chart), for a guest `c-callout c-callout--surface`. The
container `--container-public` comes from `base.html`, the space between sections (64 at the top, 104 between them from 768 px) from `c-page`, the
background is `--color-bg-page`.

**Admin**: the base template `templates/admin_base.html` extends `base.html` and replaces its blocks `header`, `main` and `footer`: an appbar instead
of the public header, no footer, the container `--container-admin`. A new admin page extends `admin_base.html`; new sections are links of the appbar
(to mark the current one the page struct needs a field `section`). Admin pages have no field `referrer` (it is only for the public header).
A page is: Page header (h1, description, actions) → a row of Stats when needed → Toolbar (tabs, filters, search) → Table or Card → Pager.
What changes data: a form with CSRF and a row in `admin_actions`, the main action on the right, a dangerous one (`danger`) in its own block with a
confirmation. On a phone a table scrolls sideways in its own container, the first column stays. Density: text 14–16.

## 6. Structure

```
frontend/css/themes.css          the palette and the themes (the dark blocks are identical: fe-sync checks it)
frontend/css/tokens.css          scales, the global focus ring
frontend/css/components/         c-* (one file per component)
frontend/css/pages/              only the layout of a page (now: styleguide)
frontend/css/{fonts,reset}.css   fonts and the reset (the grid of `body`)
templates/components/            askama macros
```

The order of the files in the cascade is `CSS_FILES` in `scripts/fe-sync.sh`. `just fe-sync` builds `static/` (the result is committed),
`just fe-check` checks it.

## 7. Origin

Design: Anastasiia Sihetii, first markup: Victor Poprozhuk (`frontend/README.md`). Of the first markup `fonts.css` and `reset.css` remain (the reset of
elements, the grid of `body`), the rest was rewritten as components.

## 8. Changing the system

1. A new value: look for the closest token first. When it does not fit twice, add a token (a color of both themes in `themes.css`, anything else in
   `tokens.css`), check the AA contrast and add it to the table in section 2.
2. A new component or variant needs at least a second place that uses it; describe it in section 4, with its states and both themes.
3. Every change: `just fe-sync`, `just verify`, `just screenshots /directory` before and after it, and a comparison in the light and the dark theme at
   375 / 768 / 1280.
4. A rule here and the code must agree: a changed rule is a change of this file in the same commit.

## 9. Checklist for a new page or component

- [ ] Only tokens; no hex, `rgba()`, fractions of a pixel or arbitrary z-index.
- [ ] The existing `c-*` components are used; no new styles for buttons, cards, fields or tables.
- [ ] Light and dark theme, AA contrast.
- [ ] 375 / 768 / 1280: the page does not scroll sideways, touch targets are at least 44 px.
- [ ] Keyboard: the focus is visible, the order makes sense; the active item has `aria-current`.
- [ ] Text in `src/text.rs`; no inline styles and scripts.
- [ ] A test of the behavior (an HTTP test of the page), `just verify` passes.
