# Scripts

Public builds do not include private data extraction or enrichment scripts.

Put organization-specific import jobs, generated JSON files, and local source
paths outside this repository. Runtime configuration belongs in
`semantics.db.user_preferences`; JACG project databases belong under an external
`db/jacg/` directory.
