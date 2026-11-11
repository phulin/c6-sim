# Stock unit definition ownership

This independent, approximate simulator builds plain serializable `UnitDef`
values. It does not use original game code or claim native parity.

`standard_rules/units.rs` constructs the 65 ordinary units, including their
ordinary capabilities. Stock construction starts with no units; the ordinary
installer rejects an existing ordinary ID instead of silently replacing it.
Research is installed before units so era lookup uses the resolved research
catalog. Other installers retain their existing order.

The removed compact `content.rs` table contained 52 IDs: 49 were superseded by
ordinary definitions, while Missionary, Apostle and Inquisitor were superseded
by complete definitions in `religion/beliefs.rs`. Those three stay with the
religion owner alongside Guru, Great Prophet and Warrior Monk. They do not need
new ordinary definitions. Other domain supplements retain their existing units
and metadata work; this change does not consolidate every content subsystem.

Civilization units require named templates. A missing template panics during
assembly with the unique and template IDs; no default unit is fabricated.
Template selection is separate from gameplay replacement metadata. Unchanged
fields retain the existing clone behavior, with the existing explicit overrides
for combat class, worker abilities and other unique capabilities.

Readiness has a small private declaration with `Set` and `Clear`. Maryannu,
War-Cart, Berserker and Viking Longship explicitly set their bonuses. Every other
unique explicitly clears template readiness, preserving the existing stats-only
readiness contract even when `catalog::register` receives customized templates.
There is no readiness inheritance declaration in the current catalog. Adding
one requires a deliberate declaration and tests, not an omitted override.
Other inherited fields are not routed through a general patch framework.

`standard_rules::install` and `catalog::register` are assembly functions, called
before editing final custom definitions. They are not runtime normalization.
The serialized `Ruleset` and `UnitDef` shapes are unchanged. Simulator creation,
readiness, queries and snapshot loading consume the supplied definitions;
clearing stock capabilities or adding custom definitions remains authoritative.
Resource compilation and unique/building finalization keep their existing order.

`tests/unit_definition_ownership.rs` checks the final stock definitions, unique
readiness set/clear behavior against custom templates, missing-template failure,
construction collisions and custom/stripped authority through snapshot loading.
The migration was also checked with a temporary full serialized final-Ruleset
before/after comparison; no large golden catalog fixture is retained.
