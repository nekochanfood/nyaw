# English Translation Guidelines

Follow the [shared writing rules](../GUIDELINES.md) for documentation and interface text. Check the feature and its placeholder values before writing. Use a friendly, matter-of-fact tone.

---

## 1. Core Principles

### 1.1 User-Centric and Action-Oriented
Frame messages around what the user sees, intends, and accomplishes—never around what the background system is computing. Describe user actions and their immediate outcomes rather than system-level triggers.

- **Avoid (System-centric)**: `Selecting an item causes the window to be mirrored to the dashboard.`
- **Prefer (User-centric)**: `Pick an app or desktop from the list to display it above the dashboard.`

### 1.2 Direct and Confident Action (Will / Imperative over Weak Possibility)
Avoid sprinkling unnecessary "can" or "could" across user actions. State actions cleanly and decisively.

- **Avoid (Weak modal)**: `You can press the button to open settings.`
- **Prefer (Direct)**: `Press the button to open Settings.`

### 1.3 Eliminate Self-Referential "Dev-Talk"
Avoid framing UI elements as substitutes, test stand-ins, or developer commentary. Features should introduce themselves naturally without explaining how the engineering team implemented them.

- **Avoid**: `During the tutorial, a practice window stands in for a real app. Choose Practice window to mirror it.`
- **Prefer**: `Use the practice window to try out navigation and interactions. Select Practice Window to open it on the dashboard.`

---

## 2. Style & Mechanics

### 2.1 Action Sequences: Direct Imperatives
When guiding the user through steps, use clear, connected imperatives. Keep the rhythm brisk and actionable.

- `Point at a screen and squeeze the grip to grab it. Pull towards you to detach it from the dashboard.`
- `Press {button} on the left controller twice to toggle the dashboard.`

For [actions and outcomes](../GUIDELINES.md#場面に応じた言い回し), use an imperative for the reader’s step and a statement for an automatic result. “Save the file. The plugin restarts automatically.” makes it clear who does what.

Translate the outcome of 反映する in context. Use “Apply” for a button, “The change takes effect immediately” for timing and “The list updates automatically” for a visible result.

### 2.2 Technical terms

Use the [term dictionary](../dictionary.json) for both translated terms and names kept in their original form. Prefer technical terms familiar to the intended audience. If familiarity is uncertain, add a short explanation in parentheses on first use. Omit implementation details unless readers need them.

### 2.3 Feedback

Confirm the result without grading the user. For errors, explain what happened and give a useful next step without assigning blame.

Make an exception for two tutorial prompts. Keep the tone friendly and conversational with `Give it a try` (`tutorial.try`) and `Great!` (`tutorial.did`).

- `Settings saved`
- `File not found. Check the path and try again.`

---

## 3. Punctuation & Formatting Conventions

### 3.1 Terminal Periods
- **Use terminal periods**:
  - Full instructional paragraphs or multi-sentence bodies (e.g., tutorial descriptions, multi-step dialog bodies).
- **Omit terminal periods**:
  - Button labels, menu items, table headers, and tab titles.
  - Brief single-sentence alerts, error messages, toast notifications, and status lines.
  - Examples:
    - `Window was minimised` (No period)
    - `Screen capture is not available on this device` (No period)
    - `Notification received` (No period)
    - `All keys are translated` (No period)

### 3.2 Spelling
- **British English**: Write UI strings in British English. Avoid American spellings and American date order.
- **Exceptions**: Keep `dialog` (computing term) and the official names of other products as they are.

| Avoid (American) | Prefer (British) | Pattern |
| :--- | :--- | :--- |
| `Color`, `Favorite`, `Behavior` | `Colour`, `Favourite`, `Behaviour` | -or → -our |
| `Center`, `Meter` (unit of length) | `Centre`, `Metre` | -er → -re |
| `Minimize`, `Localization`, `Spatialize` | `Minimise`, `Localisation`, `Spatialise` | -ize / -ization → -ise / -isation |
| `Analyze` | `Analyse` | -yze → -yse |
| `Catalog`, `Analog` | `Catalogue`, `Analogue` | -og → -ogue |
| `License` (noun), `Defense` | `Licence`, `Defence` | -se → -ce (the verb stays `license`) |
| `Canceled`, `Labeled` | `Cancelled`, `Labelled` | Double the final l |
| `Toward`, `Gray` | `Towards`, `Grey` | Word choice |
| `Nov 12` | `12 Nov` | Day before month |

### 3.3 Capitalization
- **Sentence case**: Used for titles, section headers, instructions, dialog bodies, and button labels (e.g., `Quick settings`, `Restore window`, `End tutorial`).
- **Brand & Proper Nouns**: Preserve official capitalization (`SteamVR`, `nyaw`, `Windows PowerShell`, `FPS`).

---

## 4. Term dictionary

Terms live in [`locales/dictionary.json`](../dictionary.json) and apply to the app, the website and the documentation alike.

Each entry is one concept with a `note` (in Japanese: what it means and why a term is avoided) and, per language, the fields below. An entry may cover only one language, or a term that only appears in the app or only in the documentation, such as an inconsistent spelling within the app.

| Field | Meaning |
| :--- | :--- |
| `partOfSpeech` | Choose one of the 16 categories in the [shared rules](../GUIDELINES.md) for this language. Use the base form for verbs. Split entries when the meaning or translation changes with context. |
| `use` | The term to use, including names kept in their original form |
| `avoid` | Terms to avoid, as case-insensitive regular expressions. The test `apps/web/src/i18n/dictionary.test.ts` fails when one appears in `locales/<language>/`, the strings under `apps/nyaw/plugins/` or `docs/<language>/` |
| `avoidInContext` | Terms to avoid only when they refer to this concept. They have other legitimate uses, so reviewers check them |

If the preferred term matches an app label in every language, add the translation key to the concept, for example `"appKey": "settings.title"`. The test compares each language’s `use` with the exact label in `app.toml`. Omit this key for terms with multiple alternatives or explanatory text.

Where a term is correct in a particular place (「配信」 in the OBS plugin means live streaming), list path prefixes to skip in the concept's `except`. Use `"except": ["locales/", "apps/"]` for documentation-only rules.

Only put a term in `avoid` if it cannot match an unrelated word.
