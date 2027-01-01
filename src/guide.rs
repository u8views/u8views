//! Where the signed-in user is on the way to a working counter, and what to tell them next (docs/decisions.md, "README checks and the guide"). The stage comes
//! from what the README check found (`profile_readme_checks`) and from the views counted; the rules are one pure function.

use std::time::Duration;

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use time::OffsetDateTime;

use crate::db::readme_check::{CounterState, RepoState};
use crate::github::ReadmePlace;
use crate::text;

/// How far the user is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    SignedOut,
    /// signed in, nothing known about the profile repository yet
    Checking,
    NoRepo,
    /// the repository exists, the badge is not in the README
    NoCounter,
    /// the badge is in the README, nothing has been counted yet
    WaitingForViews,
    Working,
    /// the badge was in the README and is gone
    Removed,
}

/// What the check and the counters say about one profile.
pub use crate::db::readme_check::Status as Facts;

pub fn stage(facts: Option<&Facts>) -> Stage {
    let Some(facts) = facts else {
        return Stage::SignedOut;
    };
    // a counter that was removed is the news, even if it was viewed before; otherwise views prove that it works, whatever the
    // README check says (the badge may be embedded in a way the check does not recognise)
    if facts.counter == CounterState::Removed {
        Stage::Removed
    } else if facts.total_views > 0 {
        Stage::Working
    } else if facts.counter == CounterState::Present {
        Stage::WaitingForViews
    } else if facts.repo == RepoState::Missing {
        Stage::NoRepo
    } else if facts.repo == RepoState::Exists {
        Stage::NoCounter
    } else {
        Stage::Checking
    }
}

/// A person who is still to act may have acted since the last check; the README is read again when they come back, at most this often.
pub const REFRESH_AFTER: Duration = Duration::from_secs(60);

/// Whether the page should look at the README again before it answers: only for the stages where the user is expected to do
/// something, and only when the last look (answered or not) is older than `REFRESH_AFTER`.
pub fn needs_refresh(facts: &Facts, now: OffsetDateTime) -> bool {
    let waiting = matches!(
        stage(Some(facts)),
        Stage::Checking | Stage::NoRepo | Stage::NoCounter | Stage::Removed
    );
    waiting
        && facts
            .checked_at
            .max(facts.attempted_at)
            .is_none_or(|checked| {
                now - checked
                    >= time::Duration::try_from(REFRESH_AFTER).unwrap_or(time::Duration::MINUTE)
            })
}

/// What the guide block of a page needs.
pub struct GuideView {
    /// step 2 (the repository) is done
    pub repo_done: bool,
    /// steps 3 and 4 (the badge code, the README) are done
    pub badge_done: bool,
    /// step 5 (the statistics): something has been counted
    pub working: bool,
    /// the steps start folded: everything works, so the guide is only a reference (the visitor's own choice wins, see `guide.js`)
    pub collapsed: bool,
    /// the title of the first step when it is folded
    pub repo_done_title: String,
    /// no stage is known yet (the README check has not run): no step is highlighted
    pub checking: bool,
    /// show every step in full, also the done ones (the `/guide` page is a reference, not a to-do list)
    pub full: bool,
    /// GitHub's "new repository" form with the owner, the name and the visibility filled in (a link cannot tick the README box)
    pub create_repo_url: String,
    /// GitHub's editor of the README, or its form for a new file when the repository has no README
    pub edit_readme_url: String,
    /// the text of that link
    pub edit_readme_text: &'static str,
}

impl GuideView {
    fn is_done(&self, step: u8) -> bool {
        match step {
            1 => self.repo_done,
            2 | 3 => self.badge_done,
            _ => self.working,
        }
    }

    /// The step the user is on: the first one not done. Steps 2 and 3 (copy the code, paste it) are one action, so they go together.
    fn is_current(&self, step: u8) -> bool {
        if self.checking || self.is_done(step) {
            return false;
        }
        let first = (1..=4).find(|n| !self.is_done(*n));
        first == Some(step) || (step == 3 && first == Some(2))
    }

    /// A done step shows one line instead of its help (steps 1 to 3; step 4 is only a link).
    pub fn is_compact(&self, step: u8) -> bool {
        !self.full && step <= 3 && self.is_done(step)
    }

    /// The classes of one step of the list (1 to 4).
    pub fn step_class(&self, step: u8) -> &'static str {
        match (
            self.is_done(step),
            self.is_compact(step),
            self.is_current(step),
        ) {
            (true, true, _) => "c-guide__step is-done is-compact",
            (true, false, _) => "c-guide__step is-done",
            (false, _, true) => "c-guide__step is-current",
            (false, _, false) => "c-guide__step",
        }
    }
}

fn fill(template: &str, username: &str) -> String {
    template.replace("{username}", username)
}

/// The branch of a new repository on GitHub: the best guess while the README has not been read.
const USUAL_BRANCH: &str = "main";
/// The file of a README, while it is not known, and of a new one.
const USUAL_README: &str = "README.md";
/// What a branch or a file name may have and the path of a URL may not (`/` stays: GitHub reads `edit/my/branch/README.md`).
const IN_A_PATH: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// `username` is a login (letters, digits, hyphens), so it needs no escaping in the URLs below. The steps say what is left to do:
/// there is no status banner (a removed badge or a failed look send the user back to the badge steps).
pub fn view(stage: Stage, username: &str, place: Option<&ReadmePlace>) -> GuideView {
    let branch = place.map_or(USUAL_BRANCH, |place| place.branch.as_str());
    let branch = utf8_percent_encode(branch, IN_A_PATH);
    let path = place.map_or(Some(USUAL_README), |place| place.path.as_deref());
    let (edit_readme_url, edit_readme_text) = match path {
        Some(path) => (
            format!(
                "https://github.com/{username}/{username}/edit/{branch}/{}",
                utf8_percent_encode(path, IN_A_PATH)
            ),
            text::GUIDE_STEP4_EDIT_LINK,
        ),
        None => (
            format!(
                "https://github.com/{username}/{username}/new/{branch}?filename={USUAL_README}"
            ),
            text::GUIDE_STEP4_CREATE_LINK,
        ),
    };
    GuideView {
        create_repo_url: format!(
            "https://github.com/new?owner={username}&name={username}&visibility=public"
        ),
        edit_readme_url,
        edit_readme_text,
        repo_done_title: fill(text::GUIDE_STEP2_DONE, username),
        checking: stage == Stage::Checking,
        full: false,
        repo_done: matches!(
            stage,
            Stage::NoCounter | Stage::WaitingForViews | Stage::Working | Stage::Removed
        ),
        badge_done: matches!(stage, Stage::WaitingForViews | Stage::Working),
        working: stage == Stage::Working,
        collapsed: stage == Stage::Working,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(repo: RepoState, counter: CounterState, views: i64) -> Option<Facts> {
        Some(Facts {
            repo,
            counter,
            total_views: views,
            checked_at: None,
            attempted_at: None,
            place: None,
        })
    }

    #[test]
    fn stage_follows_the_checks_and_the_views() {
        use CounterState as C;
        use RepoState as R;
        assert_eq!(stage(None), Stage::SignedOut);
        assert_eq!(
            stage(facts(R::Unknown, C::Unknown, 0).as_ref()),
            Stage::Checking
        );
        assert_eq!(
            stage(facts(R::Missing, C::Absent, 0).as_ref()),
            Stage::NoRepo
        );
        assert_eq!(
            stage(facts(R::Exists, C::Absent, 0).as_ref()),
            Stage::NoCounter
        );
        assert_eq!(
            stage(facts(R::Exists, C::Present, 0).as_ref()),
            Stage::WaitingForViews
        );
        assert_eq!(
            stage(facts(R::Exists, C::Present, 5).as_ref()),
            Stage::Working
        );
        assert_eq!(
            stage(facts(R::Exists, C::Removed, 5).as_ref()),
            Stage::Removed
        );
        // views prove it works even if the check has not seen the badge
        assert_eq!(
            stage(facts(R::Exists, C::Absent, 3).as_ref()),
            Stage::Working
        );
        assert_eq!(
            stage(facts(R::Unknown, C::Unknown, 3).as_ref()),
            Stage::Working
        );
    }

    #[test]
    fn only_a_user_who_has_to_act_triggers_a_new_look_and_not_more_than_once_a_minute() {
        let now = OffsetDateTime::UNIX_EPOCH + time::Duration::days(10);
        let mut waiting = facts(RepoState::Exists, CounterState::Absent, 0).unwrap();
        assert!(needs_refresh(&waiting, now), "never checked");
        waiting.checked_at = Some(now - time::Duration::seconds(30));
        assert!(!needs_refresh(&waiting, now), "checked half a minute ago");
        waiting.checked_at = Some(now - time::Duration::seconds(61));
        assert!(needs_refresh(&waiting, now));
        // a look that got no answer counts too, or every page load would ask GitHub again
        waiting.attempted_at = Some(now - time::Duration::seconds(5));
        assert!(!needs_refresh(&waiting, now), "tried 5 seconds ago");
        waiting.attempted_at = Some(now - time::Duration::seconds(61));
        assert!(needs_refresh(&waiting, now));

        let mut working = facts(RepoState::Exists, CounterState::Present, 9).unwrap();
        working.checked_at = Some(now - time::Duration::days(1));
        assert!(!needs_refresh(&working, now), "the daily worker covers it");
    }

    #[test]
    fn the_view_names_the_user_in_the_links() {
        let view = super::view(Stage::NoRepo, "octocat", None);
        assert_eq!(
            view.create_repo_url,
            "https://github.com/new?owner=octocat&name=octocat&visibility=public"
        );
        assert!(!view.repo_done && !view.badge_done && !view.working);
        let working = super::view(Stage::Working, "octocat", None);
        assert!(working.repo_done && working.badge_done && working.working);
        assert!(working.collapsed);
        for open in [
            Stage::Checking,
            Stage::NoRepo,
            Stage::NoCounter,
            Stage::WaitingForViews,
            Stage::Removed,
        ] {
            assert!(!super::view(open, "octocat", None).collapsed, "{open:?}");
        }
    }

    #[test]
    fn the_link_goes_to_the_readme_or_to_a_new_one() {
        let link = |place: Option<(&str, Option<&str>)>| {
            let place = place.map(|(branch, path)| ReadmePlace {
                branch: branch.to_owned(),
                path: path.map(str::to_owned),
            });
            let view = super::view(Stage::NoCounter, "octocat", place.as_ref());
            let rest = view
                .edit_readme_url
                .strip_prefix("https://github.com/octocat/octocat/");
            (rest.unwrap().to_owned(), view.edit_readme_text)
        };
        for (place, expected) in [
            (None, "edit/main/README.md"),
            (Some(("master", Some("README.md"))), "edit/master/README.md"),
            (Some(("main", Some("readme.md"))), "edit/main/readme.md"),
            (
                Some(("main", Some(".github/README.md"))),
                "edit/main/.github/README.md",
            ),
            (
                Some(("my/branch", Some("a b?.md"))),
                "edit/my/branch/a%20b%3F.md",
            ),
            (
                Some(("a#b%c", Some("README.md"))),
                "edit/a%23b%25c/README.md",
            ),
        ] {
            assert_eq!(
                link(place),
                (expected.to_owned(), text::GUIDE_STEP4_EDIT_LINK)
            );
        }
        assert_eq!(
            link(Some(("master", None))),
            (
                "new/master?filename=README.md".to_owned(),
                text::GUIDE_STEP4_CREATE_LINK
            )
        );
    }

    fn classes(stage: Stage) -> [&'static str; 4] {
        let view = super::view(stage, "octocat", None);
        [1, 2, 3, 4].map(|step| view.step_class(step))
    }

    #[test]
    fn done_steps_fold_to_a_line_and_the_next_step_is_marked() {
        let (todo, current) = ("c-guide__step", "c-guide__step is-current");
        let (done, folded) = ("c-guide__step is-done", "c-guide__step is-done is-compact");
        assert_eq!(classes(Stage::NoRepo), [current, todo, todo, todo]);
        // the badge code and the README are one action: both are marked
        assert_eq!(classes(Stage::NoCounter), [folded, current, current, todo]);
        assert_eq!(classes(Stage::Removed), [folded, current, current, todo]);
        assert_eq!(
            classes(Stage::WaitingForViews),
            [folded, folded, folded, current]
        );
        // step 4 is only a link: it stays whole
        assert_eq!(classes(Stage::Working), [folded, folded, folded, done]);
        // nothing is known yet: nothing is marked
        assert_eq!(classes(Stage::Checking), [todo, todo, todo, todo]);
        // the reference page shows everything in full
        let mut view = super::view(Stage::Working, "octocat", None);
        view.full = true;
        assert_eq!(view.step_class(1), done);
    }
}
