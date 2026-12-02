---
name: sherpa-ui-copy
description: Write or edit UI copy for the Sherpa macOS app, including while creating or revising design mocks: labels, buttons, help text, section names, menu items, empty states, permission rows, error and notice banners, tooltips, status text. Use for any user-visible string in Sherpa's interface. Not for Sherpa's own spoken or written messages.
---

# Sherpa UI copy

Draft, for the Project's agents. Interface text only. Use it whenever a mock is created or revised, so copy is settled in the mock before code; the mock is then the source of truth for the strings. Messages Sherpa sends to the person (replies, speak-ups, spoken output) get their own guidelines.

## Voice

Sherpa is a tool for developers of every experience level, including veterans who know more than the AI. Copy is plain, specific and short. It never coaches, teaches or talks down.

- Say what is true now, then what the person can do.
- Plain words. Name things by what they are, in the person's terms.
- Sentence case. Buttons are a verb or a verb and object.
- One term per thing, everywhere.

## Workflow

1. List the facts you may use: what the feature actually does (or will do once built, per the approved pitch), and any mock that already exists. Nothing else.
2. Draft each string. Every word earns its place. Lead with what the person acts on.
3. Run the deletion pass on every string.
4. Check vocabulary and honesty.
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
- **Color.** Amber means the person or a permission that is needed. Indigo means Sherpa. Do not use the color words in copy.

## Honesty

- Never say something happened when it did not. Never say something works when it is not built.
- Never state a cause, risk or outcome that is not in your fact list. No promises or dates for unbuilt features.
- No reassurance about problems the person has not raised.
- State about the person's work is not reassurance. If a failure left their file untouched, saying so is something they need.
- Do not blame the person.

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
