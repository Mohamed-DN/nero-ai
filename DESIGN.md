---
version: "alpha"
name: "NERO Instrument"
description: "Tactile precision-instrument visual identity for NERO AI consoles, technical sites, and docs. Built from Google DESIGN.md, Impeccable, Taste Skill, Unslop, and Emil Kowalski motion craft."
colors:
  dark:
    canvas: "#0E1012"
    surface: "#15181C"
    surface-raised: "#1B1F25"
    ink: "#ECEEF2"
    ink-muted: "#8C95A2"
    hairline: "rgba(255, 255, 255, 0.09)"
    hairline-strong: "rgba(255, 255, 255, 0.16)"
  light:
    canvas: "#F4F2EE"
    surface: "#FFFFFF"
    surface-raised: "#ECE9E2"
    ink: "#141619"
    ink-muted: "#5A626E"
    hairline: "rgba(20, 22, 25, 0.10)"
    hairline-strong: "rgba(20, 22, 25, 0.18)"
  signal:
    vermilion: "#D94E28"
    vermilion-hover: "#C0411E"
    on-vermilion: "#FFFFFF"
    verified: "#1F8A5B"
    warning: "#C27D16"
    danger: "#C93535"
typography:
  display:
    fontFamily: "Space Grotesk"
    fontSize: "2.75rem"
    fontWeight: "600"
    lineHeight: "1.08"
    letterSpacing: "-0.03em"
  h1:
    fontFamily: "Space Grotesk"
    fontSize: "1.5rem"
    fontWeight: "600"
    lineHeight: "1.2"
    letterSpacing: "-0.02em"
  h2:
    fontFamily: "Space Grotesk"
    fontSize: "1.05rem"
    fontWeight: "600"
    lineHeight: "1.3"
    letterSpacing: "-0.015em"
  body:
    fontFamily: "Instrument Sans"
    fontSize: "0.9375rem"
    fontWeight: "400"
    lineHeight: "1.55"
  label:
    fontFamily: "JetBrains Mono"
    fontSize: "0.72rem"
    fontWeight: "500"
    lineHeight: "1.2"
    letterSpacing: "0.06em"
  mono:
    fontFamily: "JetBrains Mono"
    fontSize: "0.8125rem"
    fontWeight: "400"
    lineHeight: "1.5"
rounded:
  xs: "4px"
  sm: "6px"
  md: "10px"
  lg: "14px"
  pill: "999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "16px"
  lg: "24px"
  xl: "40px"
  2xl: "64px"
motion:
  press:
    duration: "120ms"
    timingFunction: "cubic-bezier(0.22, 1, 0.36, 1)"
  enter:
    duration: "220ms"
    timingFunction: "cubic-bezier(0.22, 1, 0.36, 1)"
  panel:
    duration: "260ms"
    timingFunction: "cubic-bezier(0.16, 1, 0.3, 1)"
components:
  button-primary:
    backgroundColor: "{colors.signal.vermilion}"
    textColor: "{colors.signal.on-vermilion}"
    rounded: "{rounded.sm}"
    padding: "10px"
  button-primary-hover:
    backgroundColor: "{colors.signal.vermilion-hover}"
  panel-dark:
    backgroundColor: "{colors.dark.surface}"
    textColor: "{colors.dark.ink}"
    rounded: "{rounded.md}"
    padding: "20px"
  panel-light:
    backgroundColor: "{colors.light.surface}"
    textColor: "{colors.light.ink}"
    rounded: "{rounded.md}"
    padding: "20px"
---

## Overview

**NERO Instrument** draws from Braun industrial panels, Dieter Rams hardware controls, and Linear's crisp desktop typography. Every interface should feel like a calibrated lab instrument built by one engineer for daily operation, not a SaaS marketing template.

Two surfaces share one visual grammar:
- **Operational Console (Dark default, `#0E1012`):** Low-glare graphite for long coding, GPU telemetry, and terminal sessions.
- **Public Product & Docs Site (Warm Mineral Paper default, `#F4F2EE`):** High-legibility daylight paper for reading specs, benchmarks, and wiki pages. Both surfaces support instant Dark/Light and **EN / IT** switching.

## Colors

Strict restraint: neutral surfaces carry 95% of the viewport. Only one chromatic signal color drives primary actions.

- **Obsidian Graphite (`#0E1012` / `#15181C`):** Matte carbon canvas for Mission Control. Never pure `#000000`, never blue-tinted navy (`#0b1120`).
- **Mineral Paper (`#F4F2EE` / `#FFFFFF`):** Warm stone daylight ground for documentation and showcase pages. Softer than harsh `#FFFFFF` everywhere.
- **Braun Vermilion (`#D94E28`):** Sole primary CTA, active rail indicator, and key benchmark highlight. Never pair with purple, indigo, or neon cyan gradients.
- **Semantic Status Only:** Verified green (`#1F8A5B`), Amber caution (`#C27D16`), Fault red (`#C93535`). Used exclusively for real live states (container up, hook blocked, kill-switch active).

## Typography

Three deliberate type roles replace generic `Inter` / `system-ui`:

- **Display & Headings:** `Space Grotesk` with tight tracking (`-0.02em` to `-0.03em`).
- **UI & Editorial Prose:** `Instrument Sans` at `15px` (`0.9375rem`), line-height `1.55`. Maximum reading measure `68ch`.
- **Telemetry, IDs, Commands & Code:** `JetBrains Mono` with mandatory `font-variant-numeric: tabular-nums` so numbers never jitter when counters refresh.

## Layout & Spacing

- **Workbench over Card Soup:** Operational consoles use a fixed `236px` left rail (view switching + system status + language/theme controls) paired with a focused main workspace. Never dump 9 equal-weight cards onto one scrolling wall.
- **Public Site Rhythm:** Open directly on one real measured result and a working path (install / release / live console), not a decorative blob hero. Follow an 8px spacing scale (`8 / 16 / 24 / 40 / 64`).
- **Responsive Breakpoints:** Collapse the left rail into a compact top bar below `960px`. Tables scroll horizontally inside a bordered frame without breaking viewport width.

## Elevation & Depth

- **Hairline Shadows Over Thick Borders (Emil Kowalski rule):** Separate layers with subtle `1px` translucent borders (`rgba(255,255,255,0.09)` in dark, `rgba(20,22,25,0.10)` in light) combined with soft single-direction elevation shadows only on overlays (`Cmd+K` command palette, modals).
- **Zero Neon Glows:** Never put `box-shadow: 0 0 24px cyan/purple` around buttons or cards.

## Shapes

- Small, mechanical corner radii: `6px` for buttons and inputs, `10px` for panels, `14px` for dialogs.
- Pill badges (`999px`) reserved strictly for compact live status indicators (max 1 status indicator per header row).

## Motion & Micro-interaction

- **Ease-Out Only on Enter (`cubic-bezier(0.22, 1, 0.36, 1)`):** Never use `ease-in` for entering dialogs or panel switches.
- **Fast Feedback (`120ms`):** Tactile `transform: scale(0.985)` on button active press; `220ms` subtle opacity + `4px` Y-shift when switching console views.
- **Interruptible & Respectful:** Animate only `transform` and `opacity`. Honor `@media (prefers-reduced-motion: reduce)` by disabling all movement. Never animate layout numbers or idle decorative elements.

## Voice & Content Strategy

Follow `stop-slop` and `Humanizer` rules across both **English (`en`)** and **Italian (`it`)**:

- State concrete facts with file paths, versions, or measured numbers.
- Cut throat-clearing openers, adverbs, empty buzzwords (*revolutionary, cutting-edge, seamless, delve, leverage, empower*), and repetitive "not X, it's Y" contrasts.
- Keep labels direct: `"PG19: LIVE"`, `"Run benchmark"`, `"Sync to Qdrant"`.
- If a feature is unverified on hardware, mark it explicitly (`Unverified` / `Non verificato`).

## Components

- **Console Shell** → `@crates/nero-control-plane/src/static/index.html` — Left rail navigation, top telemetry strip (`PG19`, `Valkey 9`, `OPA v1`, `Basalt`), focused view tabs (`Chat`, `/goal & Hooks`, `Sentinel Fleet`, `Observability & Vector`, `Governance`).
- **Public Site** → `@site/index.html` — Bilingual (`EN | IT`) static documentation & benchmark showcase with interactive 4-axis audit table and Karpathy Wiki reader.
- **Command Palette** → `Cmd+K` / `Ctrl+K` quick actions with backdrop blur and keyboard arrow navigation.

## Do's and Don'ts

- **Do** show real numbers with units (`261.87 tok/s`, `14,397 MiB`, `1.75 ms`) in `tabular-nums`.
- **Do** test worst-case data: empty lists, 0 spans, long model names, offline services (`break-ui`).
- **Do** keep `EN` and `IT` copy native and concise, never literal machine-translated filler.
- **Don't** use purple-to-blue gradients, cyan neon glows, emoji prefixes on every heading, or cards nested inside cards.
- **Don't** invent placeholder KPIs or fake GPU percentages when a sensor is unavailable.
- **Don't** ship generic Inter-on-dark-navy dashboards.
