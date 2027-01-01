-- The file of the README (its name can differ: readme.md, .github/README.md). NULL with a known branch: the repository has no README
ALTER TABLE profile_readme_checks
    ADD COLUMN readme_path TEXT NULL;

-- so far the branch was stored only when there was a README
UPDATE profile_readme_checks
SET readme_path = 'README.md'
WHERE readme_branch IS NOT NULL;
