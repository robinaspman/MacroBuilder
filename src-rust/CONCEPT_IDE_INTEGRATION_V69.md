# MacroCoder-IDE Concept Integration v69

This patches the existing `assets/macrocoder-ide` Rust workspace so it can consume MacroCoder backend concept envelopes directly.

## What the IDE now understands

MacroCoder backend emits a `MissionConceptEnvelope` from the four operational concepts:

- Ruler / Chess: tactical route and risk
- Archetypes: runtime behavior policy
- Fractal Bindings: function → module → binary → server → fleet scale
- Sims / Civ Code City: visual work zones such as Police, Court, Hospital, Spa, Cemetery, Metro, Economy, Power Grid, City Hall

The IDE now turns that envelope into:

- status badges
- decorations
- diagnostics/problems
- command-palette payloads
- mission panels
- security overlays
- sidebar rows

## New IDE modules

- `mc-editor/src/concept_overlay.rs`
- `mc-workbench/src/concept_panel.rs`
- `mc-commands/src/concept_commands.rs`
- `mc-services::ConceptEnvelopeService`

## New command IDs

- `macrocoder.concept.preview`
- `macrocoder.concept.diagnostics`
- `macrocoder.concept.status`
- `macrocoder.mission.panel`
- `macrocoder.security.overlay`

## Security model

- envelope strings are bounded
- control characters are stripped
- secret-looking tokens are redacted
- high/critical risk produces approval diagnostics
- Police/Court/PowerGrid zones enable security overlays
- the IDE receives sanitized concept metadata, not raw client secrets or API tokens

## Intended flow

```text
MacroCoder backend
  -> src/ide_bridge.rs creates IdeConceptFrame
  -> MacroCoder Terminal or local file/RPC forwards frame
  -> mc-services ConceptEnvelopeService stores latest JSON
  -> mc-editor concept_overlay converts to IDE diagnostics/decorations
  -> mc-workbench concept_panel renders sidebar/status/panel
```

This keeps MacroCoder-IDE as the visual/operator surface while the backend remains the concept authority.
