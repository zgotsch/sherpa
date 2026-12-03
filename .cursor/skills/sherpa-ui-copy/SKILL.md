---
name: sherpa-ui-copy
description: Write or edit UI copy for the Sherpa macOS app, including while creating or revising design mocks: labels, buttons, help text, section names, menu items, empty states, permission rows, error and notice banners, tooltips, status text, confirmations, VoiceOver names. Use for any user-visible string in Sherpa's interface. Not for Sherpa's own spoken or written messages.
---

# Sherpa UI copy

Draft, for the Project's agents. Interface text only. Use it whenever a mock is created or revised, so copy is settled in the mock before code; the mock is then the source of truth for the strings. Messages Sherpa sends to the person (replies, speak-ups, spoken output) get their own guidelines.

This file is the Sherpa layer: voice, vocabulary, honesty, the deletion pass and the mock workflow. For element-level craft, open the file in Craft references that matches the element, from the installed skills below. **On any conflict, this file wins.** A referenced banned-word list, voice chart, default tone or output format cannot override our vocabulary, honesty rules, deletion pass or the one-string output format below.

## Required skills

These must be installed so this skill can load their references (and so those files stay current). Install is the user's job — the agent must never run an install command or install these skills itself. Before writing copy, check that each one is installed by opening its `SKILL.md` or a cited reference. If one is missing, do not run any install command. Continue with this file's rules only. In the same reply, tell the user which skill is missing and give them the install command below to run. Never fail silently and never block the work.

Do not load those skills' voice charts, banned-word lists or default tones. Do not follow a referenced format that asks for alternatives or rationale.

The install commands below are information for the user, not agent steps.

1. **content-designer ux-writing** — https://github.com/content-designer/ux-writing-skill

```bash
npx skills add content-designer/ux-writing-skill
```

2. **Mikefluff microcopy** — https://github.com/Mikefluff/skills (skill: `microcopy`)

```bash
npx skills add https://github.com/mikefluff/skills --skill microcopy
```

3. **hueyexe ux-writing-content-design** — https://github.com/hueyexe/frontend-agent-skills

```bash
npx skills@latest add hueyexe/frontend-agent-skills --skill ux-writing-content-design
```

## Voice

Sherpa is a tool for developers of every experience level, including veterans who know more than the AI. Copy is plain, specific and short. It never coaches, teaches or talks down.

- Say what is true now, then what the person can do.
- Plain words. Name things by what they are, in the person's terms, not in ours.
- Sentence case. Buttons are a verb or a verb and object.
- One term per thing, everywhere.
- Short, but not cryptic. If a short line needs the rest of the screen to make sense, add the object or the next action.

## Workflow

1. List the facts you may use: what the feature actually does (or will do once built, per the approved pitch), and any mock that already exists. Nothing else.
2. Check the required skills are installed. Identify the element, open the matching Craft reference, and draft to that shape. Every word earns its place. Lead with what the person acts on.
3. Run the deletion pass on every string.
4. Check vocabulary, honesty and accessibility.
5. Return one final string per element, labeled. Show a removed string as `(deleted)`. No alternatives or commentary. Keep placeholders such as `{app}` and `{err}` exactly as written.

## Deletion pass (mandatory, after drafting)

Prompt, verbatim (from Carl Vellotti, h/t @chaotictransfem):

> Go through every piece of text in this UI. Don't ask how to phrase it, ask whether it should exist. Delete anything that repeats the label next to it, reassures me about a problem I never had, or explains a decision. Keep only what I can't act without.

An empty result is allowed. If the label and the control already say it, the string is `(deleted)`.

## Vocabulary

- **Focused app.** Never "front", "frontmost" or "in front".
- **Feature names, exactly:** Show line, Allow, Decline, Undo, Replies, Access, Pause, Ask Sherpa.
- **The app is "Sherpa".** No other name or nickname.
- **No coaching, tutor or teaching words:** coach, tutor, teach, lesson, student, mentor, "learn".
- **Color.** Amber means the person or a permission that is needed. Indigo means Sherpa. Do not use the color words in copy. Color, icon or position is never the only cue: pair it with words, or with a spoken name if the mark is the only cue.

## Honesty

- Never say something happened when it did not. Never say something works when it is not built.
- Never state a cause, risk or outcome that is not in your fact list. No promises or dates for unbuilt features.
- No reassurance about problems the person has not raised.
- State about the person's work is not reassurance. If a failure left their file untouched, saying so is something they need.
- Do not blame the person.

## Craft references

Paths are inside each installed skill, from that skill's root.

| Use for | File |
|---|---|
| Errors, empty states, buttons, permission and success patterns | `ux-writing/references/patterns-detailed.md` |
| VoiceOver names; don't rely on color alone | `ux-writing/references/accessibility-guidelines.md` |
| Element shapes: buttons, helpers, tooltips, confirmations, toasts | `microcopy/references/element-types.md` |
| Length ceilings (ceilings, not targets) | `microcopy/references/length-budgets.md` |
| Specific failure, next step, no blame | `microcopy/references/rules.md` |
| Too-short labels, disabled controls, copy after the design is frozen | `ux-writing-content-design/references/anti-patterns.md` |

## Illustrations

These show a principle. They are not strings to copy.

| Principle | Weaker | Stronger |
|---|---|---|
| Delete the reassurance | Saved to Keychain. Never logged. | Saved to Keychain. |
| Vocabulary is fixed | Add frontmost app | Add focused app |
| State, then action | Something went wrong with Screen Recording. Please fix it. | Screen Recording is on but isn't working. Turn it off and on, then Recheck. |

## Scope limits

- UI copy only. Do not write Sherpa's replies, speak-ups, or spoken text.
- When making a mock, write its copy with this skill. Once a mock is approved, do not edit it to fit new copy; shorten the copy instead.
