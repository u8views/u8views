-- The default branch of the profile repository (`main`, `master`, ...), for the link of the guide to the editor of the README:
-- GitHub has no address for "the default branch" there (docs/decisions.md, "README checks and the guide"). Comes with the README,
-- so it is NULL when it is not known: not checked since this column exists, or no README.
ALTER TABLE profile_readme_checks
    ADD COLUMN readme_branch TEXT NULL;
