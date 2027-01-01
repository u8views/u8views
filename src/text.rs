//! Every user-visible string lives here, so a message catalog (localization) can replace this module later
//! without touching handlers or templates. One language for now.

pub const BADGE_VIEWS_PER_DAY: &str = "Views per day";
pub const BADGE_VIEWS_PER_WEEK: &str = "Views per week";
pub const BADGE_VIEWS_PER_MONTH: &str = "Views per month";
pub const BADGE_TOTAL_VIEWS: &str = "Total views";

/// Labels of the combined badge: it starts with the full phrase ("Views per day"), the rest continue it.
pub const BADGE_PER_WEEK: &str = "per week";
pub const BADGE_PER_MONTH: &str = "per month";
pub const BADGE_TOTAL: &str = "total";

/// Text of the error badge (`.svg` endpoints): the label and what went wrong.
pub const BADGE_ERROR_LABEL: &str = "u8views";
pub const BADGE_ERROR_PROFILE_NOT_FOUND: &str = "profile not found";
pub const BADGE_ERROR_UNAVAILABLE: &str = "temporarily unavailable";

/// `error_message` of the JSON endpoints.
pub const ERROR_PROFILE_NOT_FOUND: &str = "Profile not found";
pub const ERROR_DATABASE: &str = "Database error";
pub const ERROR_BADGE: &str = "Cannot generate badge";

// ─── Pages (UI language: English) ───

pub const SITE_NAME: &str = "u8views";
pub const STYLEGUIDE_TITLE: &str = "Design system: u8views";
pub const NAV_SIGN_IN: &str = "Log in with GitHub";
pub const NAV_SIGN_OUT: &str = "Log out";
pub const THEME_TITLE: &str = "Theme";
pub const THEME_SYSTEM: &str = "System";
pub const THEME_LIGHT: &str = "Light";
pub const THEME_DARK: &str = "Dark";
pub const LOGO_ALT: &str = "u8views logo";

pub const HERO_TITLE: &str = "Count the views of your GitHub profile";
pub const HERO_SUBTITLE: &str = "Add one line to your profile README. Get a live badge with views per day, week, month and in total, plus a chart of the last month.";
pub const HERO_NOTE: &str = "Public data only: your GitHub user ID and username.";

pub const FOOTER_SUBTITLE: &str = "Views counter and views statistics for your GitHub profile";
pub const FOOTER_PROJECT_LINK: &str = "View the project on GitHub";
pub const FOOTER_SUPPORT_SAVE_LIFE: &str = "Come Back Alive";
pub const FOOTER_SUPPORT_NBU: &str = "National Bank of Ukraine: support the Armed Forces";
pub const FOOTER_SUPPORT_WAR: &str = "war.ukraine.ua";
pub const FOOTER_COPYRIGHT: &str = "\u{a9} 2023\u{2013}2026 u8views";
pub const FLAG_ALT: &str = "Flag of Ukraine";
pub const MAP_ALT: &str = "Map of Ukraine";
pub const FOOTER_SUPPORT: &str = "Support";

pub const HOME_LAZY_TITLE: &str = "Let us do the README part";
pub const HOME_LAZY_TEXT: &str = "Sign in with GitHub and we may open a pull request in your profile repository that adds the badge for you. You merge it or close it; if you close it, we never open another one.";
pub const HOME_READY_TITLE: &str = "Ready to count your views?";
pub const HOME_READY_TEXT: &str = "Sign in with GitHub. We only get your public user ID and username: no email and no access to your private repositories. Then add the counter yourself, or let us open a pull request that does it.";
pub const HERO_VIEW_STATISTICS: &str = "View your statistics";

pub const EXAMPLE_BADGE_TITLE: &str = "Example badge";
pub const EXAMPLE_BADGE_TEXT: &str =
    "This is what goes into your README. The numbers here are made up; yours update on every load.";
pub const EXAMPLE_STATS_TITLE: &str = "Charts on your page";
pub const EXAMPLE_STATS_TEXT: &str = "Views per day for the last month, on your page. Sample data.";

pub const WHY_PRIVACY_TITLE: &str = "Only public data";
pub const WHY_PRIVACY_TEXT: &str = "We store your public GitHub user ID and username and the view counts. We ask GitHub for no permissions, read only what anyone can see, and you can delete your profile at any time.";
pub const WHY_OPEN_TITLE: &str = "Free and open source";
pub const WHY_OPEN_TEXT: &str =
    "u8views is free to use, and its code is open source under the MIT license.";
pub const WHY_COUNT_TITLE: &str = "What is counted";
pub const WHY_COUNT_TEXT: &str = "A view is a load of the badge image by GitHub when a page with your badge is opened. It counts page loads, not unique visitors.";
pub const HISTORY_TITLE: &str = "Recently joined";
pub const HISTORY_SUBTITLE: &str = "Latest profiles whose badge is live and has been viewed.";
pub const HISTORY_USER: &str = "User";
pub const HISTORY_BADGE: &str = "Badge";
pub const HISTORY_TIME: &str = "Joined";
pub const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The profile the guide shows as an example to a visitor who is not signed in (GitHub's mascot account).
pub const EXAMPLE_USERNAME: &str = "octocat";
pub const EXAMPLE_PROVIDER_USER_ID: &str = "583231";

pub const FOOTER_STATS_LINK: &str = "u8views in numbers";
pub const STATS_TITLE: &str = "u8views in numbers: profiles and views";
pub const STATS_HEADING: &str = "u8views in numbers";
pub const STATS_TEXT: &str = "How many GitHub profiles use u8views, how many views its badges have counted, when they are looked at, and what the database behind them looks like. The numbers are public and name nobody. A profile that asked to be forgotten is counted until its data is erased, 30 days after the request.";
pub const STATS_PROFILES: &str = "Profiles";
pub const STATS_VIEWS: &str = "Views counted";
pub const STATS_NEW_WEEK: &str = "New this week";
pub const STATS_CHART_TITLE: &str = "New profiles per day, last month";

pub const STATS_GROWTH_HEADING: &str = "Growth";
pub const STATS_GROWTH_TEXT: &str =
    "Who uses u8views, how they found it, and how the number grows.";
pub const STATS_FRIENDS: &str = "Joined through a friend";
pub const STATS_REFERRERS: &str = "Friends who invited someone";
pub const STATS_WITH_COUNTER: &str = "Badge in a README";
pub const STATS_SINCE: &str = "Counting since";
pub const STATS_CHART_PROFILES_TITLE: &str = "Profiles at the end of each month";
pub const STATS_DAILY_HEADING: &str = "New profiles per day";
pub const STATS_PROFILES_HEADING: &str = "All profiles, month by month";

pub const STATS_VIEWS_HEADING: &str = "Views";
pub const STATS_VIEWS_TEXT: &str =
    "What the badges counted. A profile is active in a period when its badge was viewed in it.";
pub const STATS_ACTIVE_DAY: &str = "Active profiles, 24 hours";
pub const STATS_ACTIVE_WEEK: &str = "Active profiles, 7 days";
pub const STATS_MEDIAN: &str = "Median views per profile";
pub const STATS_OVER_100: &str = "Profiles with 100+ views";
pub const STATS_OVER_1000: &str = "Profiles with 1000+ views";
pub const STATS_OVER_10000: &str = "Profiles with 10000+ views";
pub const STATS_MONTHS_HEADING: &str = "Views per month";
pub const STATS_MONTHS_CHART_TITLE: &str = "Views per month, all time";
/// The number is `CHART_VIEWS_PER_PROFILE` (src/db/stats.rs).
pub const STATS_MONTHS_NOTE: &str = "One profile adds at most 10,000 views a month to the chart and to the views per profile, so that a script that loads a single badge does not hide everybody else. The Views column has all the views. The current month is not over yet.";
pub const STATS_COL_MONTH: &str = "Month";
pub const STATS_COL_VIEWS: &str = "Views";
pub const STATS_COL_ACTIVE: &str = "Active profiles";
pub const STATS_COL_PER_PROFILE: &str = "Views per profile";
pub const STATS_COL_NEW: &str = "New profiles";
pub const STATS_COL_EMPTY: &str = "No views yet";
pub const STATS_HEATMAP_HEADING: &str = "When the badges are viewed";
pub const STATS_HEATMAP_TEXT: &str =
    "Views by day of the week and hour of the day (UTC), the last 90 days. Darker is busier.";
pub const STATS_HEATMAP_TITLE: &str =
    "Views by day of the week and hour of the day, UTC, last 90 days";
pub const STATS_HEATMAP_UNIT: &str = "UTC";
pub const WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// The fold under a chart. The name of the chart follows it for screen readers.
pub const CHART_TABLE_TOGGLE: &str = "Show as a table";
pub const CHART_COL_DAY: &str = "Day";
pub const CHART_COL_SIGNUPS: &str = "Sign-ups";
pub const STATS_HEATMAP_COL_HOUR: &str = "Hour (UTC)";

pub const STATS_ENGINE_HEADING: &str = "Under the hood";
pub const STATS_ENGINE_TEXT: &str = "The database behind the badges. Every profile keeps its views hour by hour, so this is the table that grows.";
pub const STATS_ENGINE_TABLE: &str = "Hourly views table";
pub const STATS_ENGINE_INDEXES: &str = "of it indexes";
pub const STATS_ENGINE_ROWS: &str = "Rows (estimate)";
pub const STATS_ENGINE_PER_PROFILE: &str = "Table per profile";
pub const STATS_ENGINE_DATABASE: &str = "Whole database";

pub const PROFILE_VIEWS_HEADING: &str = "Profile views per day";
pub const PROFILE_VIEWS_CHART_TITLE: &str = "Profile views per day, last month";
pub const PROFILE_REFERRAL_HEADING: &str = "Sign-ups through this page";
pub const PROFILE_REFERRAL_CHART_TITLE: &str =
    "Profiles registered through your page per day, last month";

pub const INDEX_TITLE: &str = "u8views: profile views counter";

pub const PROFILE_HEADING_SUFFIX: &str = ": GitHub profile views";
pub const PROFILE_TITLE_SUFFIX: &str = ": GitHub profile views | u8views";
/// `{username}`, `{total}` and `{month}` are filled by the page.
pub const PROFILE_DESCRIPTION: &str = "GitHub profile views of {username}: {total} in total, {month} in the last month. Counted by u8views.";
pub const PROFILE_DESCRIPTION_EMPTY: &str =
    "GitHub profile {username} on u8views, the profile views counter.";
pub const INDEX_DESCRIPTION: &str = "Free, open source GitHub profile views counter. Add one line to your README for a live badge with views per day, week, month and total, plus charts.";
pub const STATS_DESCRIPTION: &str = "How many GitHub profiles use u8views, how many views its badges have counted, and how many profiles joined each day.";
pub const NOT_FOUND_TITLE: &str = "Profile not found: u8views";
pub const NOT_FOUND_HEADING: &str = "Profile not found";
pub const NOT_FOUND_TEXT: &str = "There is no u8views profile with this name. The person may not have signed up yet, or has deleted the profile.";
pub const NOT_FOUND_HOME: &str = "Go to the home page";
pub const PROFILE_PHOTO_ALT: &str = "profile photo";
pub const PROFILE_BADGE_ALT: &str = "profile views";
pub const PROFILE_BADGE_TITLE: &str = "Profile badge";
pub const PROFILE_BADGE_SUBTITLE: &str = "Copy the badge and place it on your GitHub profile";
pub const BADGE_CODE_MARKDOWN: &str = "Markdown:";
pub const BADGE_CODE_HTML: &str = "HTML:";
pub const PROFILE_COPY_ALT: &str = "copy";
/// Said by a screen reader after a click on a copy button.
pub const COPY_DONE: &str = "Copied";
pub const PROFILE_ACTION_TITLE: &str = "Get your own views counter";
pub const PROFILE_ACTION_SUBTITLE: &str =
    "Add one line to your profile README. The badge and the charts are free.";

/// A page that says why the login (or the deletion) did not go on, or that the address leads nowhere, with one button that
/// leads out of it.
pub struct Notice {
    pub heading: &'static str,
    pub text: &'static str,
    pub action: &'static str,
    pub href: &'static str,
}

pub const NOTICE_SIGN_IN_FAILED: Notice = Notice {
    heading: "Logging in failed",
    text: "GitHub did not confirm the login, or it took too long. Please try again.",
    action: NAV_SIGN_IN,
    href: "/login/github",
};
pub const NOTICE_SIGN_IN_CANCELLED: Notice = Notice {
    heading: "You cancelled the login",
    text: "Nothing was saved. You can log in at any time.",
    action: NAV_SIGN_IN,
    href: "/login/github",
};
pub const NOTICE_SIGN_IN_UNAVAILABLE: Notice = Notice {
    heading: "Logging in is not available right now",
    text: "Please come back later. The badges keep counting.",
    action: NOT_FOUND_HOME,
    href: "/",
};
pub const NOTICE_TOO_MANY_REQUESTS: Notice = Notice {
    heading: "Too many attempts",
    text: "Please wait a minute and try again.",
    action: NOT_FOUND_HOME,
    href: "/",
};
pub const NOTICE_PAGE_NOT_FOUND: Notice = Notice {
    heading: "Page not found",
    text: "There is no page at this address. Please check the link.",
    action: NOT_FOUND_HOME,
    href: "/",
};
pub const NOTICE_SERVER_ERROR: Notice = Notice {
    heading: "Something went wrong",
    text: "It is a fault on our side. Please try again later.",
    action: NOT_FOUND_HOME,
    href: "/",
};
pub const NOTICE_LOGOUT_OUTDATED: Notice = Notice {
    heading: "You are still logged in",
    text: "The page you logged out from was out of date. Open any page again and log out there.",
    action: NOT_FOUND_HOME,
    href: "/",
};
pub const PAGE_SERVER_ERROR: &str = "Something went wrong, please try again later";

pub const SITEMAP_LIMIT_INVALID: &str =
    "limit must be between 1 and the maximum, offset must not be negative";

// ─── Admin (/admin, docs/decisions.md, "Admin"): the search for a profile, and its deletion when the owner asked by email ───

pub const ADMIN_NOT_FOUND: &str = "Not found";
pub const ADMIN_BAR_LABEL: &str = "Admin";
pub const ADMIN_BAR_PUBLIC_SITE: &str = "Public site";
pub const ADMIN_FORBIDDEN: &str = "Forbidden";
pub const ADMIN_COL_USER: &str = "User";
pub const ADMIN_COL_STATE: &str = "State";
pub const ADMIN_COL_REGISTERED: &str = "Registered";
pub const ADMIN_COL_VIEWS: &str = "Total views";
pub const ADMIN_EMPTY: &str = "Nobody here";
pub const ADMIN_NEVER: &str = "\u{2014}";
pub const ADMIN_GITHUB_LINK: &str = "GitHub";
pub const ADMIN_PROFILE_LINK: &str = "u8views";

pub const ADMIN_PROFILE_FIND_TITLE: &str = "Find a profile: u8views";
pub const ADMIN_PROFILE_FIND_HEADING: &str = "Find a profile";
pub const ADMIN_PROFILE_FIND_LABEL: &str = "Username (current or earlier) or GitHub user ID";
pub const ADMIN_PROFILE_FIND_BUTTON: &str = "Find";
pub const ADMIN_PROFILE_FIND_ANOTHER: &str = "Find another";
pub const ADMIN_PROFILE_TITLE: &str = "Profile of";
pub const ADMIN_PROFILE_LINKS: &str = "Pages";
pub const ADMIN_PROFILE_GITHUB_ID: &str = "GitHub user ID";
pub const ADMIN_PROFILE_BY_ID: &str = "Does the account still exist?";
pub const ADMIN_PROFILE_FORMER: &str = "Earlier usernames";
pub const ADMIN_PROFILE_LAST_LOGIN: &str = "Last login";
pub const ADMIN_PROFILE_VISIBLE: &str = "visible";
pub const ADMIN_PROFILE_HIDDEN: &str = "hidden";
pub const ADMIN_PROFILE_HIDDEN_TITLE: &str = "This profile is deleted";
pub const ADMIN_PROFILE_HIDDEN_SINCE: &str = "Hidden since";
pub const ADMIN_PROFILE_ERASED_AFTER: &str = "The data is erased after";
pub const ADMIN_PROFILE_RESTORE: &str = "If the owner logs in before that, the profile comes back.";
pub const ADMIN_PROFILE_DELETE_TEXT: &str =
    "Hides the profile and the badge at once, ends its sessions and erases the data after 30 days.";
pub const ADMIN_PROFILE_DELETE_CHECK: &str = "Only when the owner of the GitHub account asked for it and could not do it themselves. Check first that the letter is from them.";
pub const ADMIN_PROFILE_CONFIRM_LABEL: &str = "Type the username to confirm";
pub const ADMIN_PROFILE_WRONG_NAME: &str =
    "That is not the username of this profile. Nothing was deleted.";
pub const ADMIN_PROFILE_OWN: &str = "This is your own profile. It is deleted from its own page:";

// ─── Guide (the illustrated steps, docs/decisions.md, "README checks and the guide") ───

/// The short guide of a visitor who is not signed in: three steps; the long help (a repository, the README) is under the last one.
pub const GUIDE_GUEST_TITLE: &str = "Get your badge in three steps";
pub const GUIDE_GUEST_STEP1_TITLE: &str = "Log in with GitHub";
pub const GUIDE_GUEST_STEP1_TEXT: &str = "We read only your public GitHub user ID and username.";
pub const GUIDE_GUEST_STEP2_TITLE: &str = "Copy the badge code";
pub const GUIDE_GUEST_STEP3_TITLE: &str = "Paste it into your profile README.md";
pub const GUIDE_GUEST_STEP3_TEXT: &str =
    "Anywhere in the file works. The badge shows on your profile as soon as you commit.";

pub const GUIDE_TITLE: &str = "Follow these steps to get started:";
pub const GUIDE_STEP2_TITLE: &str =
    "Create a public repository with the same name as your username";
/// The first step when it is done. `{username}` is replaced by the account's login.
pub const GUIDE_STEP2_DONE: &str = "Public repository {username}/{username} is created";
pub const GUIDE_STEP2_LINK: &str = "Go to create repository";
pub const GUIDE_OWNER: &str = "Owner";
pub const GUIDE_REPOSITORY_NAME: &str = "Repository name";
pub const GUIDE_REPO_IS_A: &str = "is a \u{2728}";
pub const GUIDE_REPO_SPECIAL: &str = "special";
pub const GUIDE_REPO_DESCRIPTION: &str = "\u{2728} repository that you can use to add a README.md to your GitHub profile. Make sure it's public and initialize it with a";
pub const GUIDE_REPO_README: &str = "README";
pub const GUIDE_REPO_TO_START: &str = "to get started.";
pub const GUIDE_README_HINT: &str = "Before you press \"Create repository\", switch \"Add README\" to \"On\": the link fills in the owner, the name and \"Public\", but cannot turn the README on.";
pub const GUIDE_CREATE_REPOSITORY: &str = "Create repository";
pub const GUIDE_STEP3_TITLE: &str = "Copy a badge code from your profile page";
pub const GUIDE_STEP4_TITLE: &str = "Add a badge to GitHub profile";
pub const GUIDE_STEP4_EDIT_LINK: &str = "Go to edit the README.md file";
/// The same link when the repository has no README.
pub const GUIDE_STEP4_CREATE_LINK: &str = "Go to create the README.md file";
pub const GUIDE_NAV_OVERVIEW: &str = "Overview";
pub const GUIDE_NAV_REPOSITORIES: &str = "Repositories";
pub const GUIDE_NAV_PROJECTS: &str = "Projects";
pub const GUIDE_NAV_PACKAGES: &str = "Packages";
pub const GUIDE_NAV_STARS: &str = "Stars";
pub const GUIDE_README_FILE: &str = "README.md";
pub const GUIDE_HI_THERE: &str = "Hi there \u{1f44b}";
pub const GUIDE_HI_THERE_HEADING: &str = "### Hi there \u{1f44b}";
pub const GUIDE_POPULAR_REPOSITORIES: &str = "Popular repositories";
pub const GUIDE_PUBLIC: &str = "Public";
pub const GUIDE_STEP4_ADD: &str =
    "and add the counter to the README.md file using the Markdown syntax";
pub const GUIDE_SPECIAL_REPO_NOTE: &str =
    "is a special repository: its README.md will appear on your profile!";
pub const GUIDE_STEP5_TITLE: &str = "View and analyze views statistics for your GitHub profile";
pub const GUIDE_TOGGLE: &str = "Show or hide the steps";
pub const GUIDE_STEP5_LINK: &str = "Open my statistics";
pub const GUIDE_STEP5_SUBTITLE: &str =
    "Your u8views page shows the views per day and how many people signed up through it.";

pub const GUIDE_ALT_COPY: &str = "copy";
pub const GUIDE_ALT_EDIT: &str = "Edit";
pub const GUIDE_PROFILE_PHOTO_ALT: &str = "profile photo";

// ─── Delete profile (docs/decisions.md, "Deleting a profile") ───

pub const DELETE_BUTTON: &str = "Delete profile";
pub const DELETE_ZONE_SUMMARY: &str = "Danger zone";
pub const DELETE_ZONE_TEXT: &str =
    "Hides your profile and your badge at once and erases your data after 30 days.";
pub const DELETE_TITLE: &str = "Delete profile: u8views";
pub const DELETE_HEADING: &str = "Delete profile";
pub const DELETE_INTRO: &str = "This hides your profile and your badge at once and ends your sessions. After 30 days everything we stored about you is erased for good: your GitHub user ID and username, your view counts and statistics, and the referral links. A badge in your README then shows \"profile not found\" and counts nothing.";
pub const DELETE_UNDO: &str =
    "Changed your mind? Log in again within 30 days and the profile comes back as it was.";
pub const DELETE_README_NOTE: &str =
    "Remove the badge from your README yourself: we cannot edit it.";
pub const DELETE_PR_NOTE: &str =
    "If we opened a pull request in your profile repository, you can simply close it.";
pub const DELETE_STEP_AUTH: &str = "First, confirm with GitHub that it is you:";
pub const DELETE_AUTH_BUTTON: &str = "Confirm with GitHub";
pub const DELETE_CONFIRMED: &str = "Confirmed. This is the last step:";
pub const DELETE_CONFIRM_BUTTON: &str = "Delete my profile";
pub const DELETE_CANCEL: &str = "Cancel";
const DELETE_START_AGAIN: &str = "Start again";
pub const NOTICE_DELETE_EXPIRED: Notice = Notice {
    heading: "Nothing was deleted",
    text: "The confirmation has expired or the form is not valid.",
    action: DELETE_START_AGAIN,
    href: "/delete",
};
pub const NOTICE_DELETE_WRONG_ACCOUNT: Notice = Notice {
    heading: "Nothing was deleted",
    text: "You signed in to another GitHub account. Switch to the account of this profile on GitHub and start again.",
    action: DELETE_START_AGAIN,
    href: "/delete",
};
pub const NOTICE_DELETE_CANCELLED: Notice = Notice {
    heading: "Nothing was deleted",
    text: "You cancelled the confirmation on GitHub.",
    action: DELETE_START_AGAIN,
    href: "/delete",
};
pub const NOTICE_DELETE_NOT_CONFIRMED: Notice = Notice {
    heading: "Nothing was deleted",
    text: "GitHub did not confirm that it is you, or it took too long.",
    action: DELETE_START_AGAIN,
    href: "/delete",
};
pub const DELETED_TITLE: &str = "Profile deleted: u8views";
pub const DELETED_HEADING: &str = "Your profile is deleted";
pub const DELETED_TEXT: &str = "It is hidden now and the data will be erased in 30 days. Log in again before that if you want it back.";
pub const DELETED_GITHUB_NOTE: &str =
    "GitHub still lists u8views among the apps you authorized. Only you can remove it there:";
pub const DELETED_GITHUB_LINK: &str = "Authorized OAuth Apps";
pub const GITHUB_AUTHORIZED_APPS_URL: &str = "https://github.com/settings/applications";
pub const DELETED_HOME: &str = "Back to the main page";

// ─── Content pages: /guide, /badges, /faq, /privacy ───

pub const PROJECT_REPO_URL: &str = "https://github.com/u8views/u8views";
pub const FOOTER_GUIDE_LINK: &str = "How it works";
pub const FOOTER_BADGES_LINK: &str = "Badge styles";
pub const FOOTER_FAQ_LINK: &str = "Questions and answers";
pub const FOOTER_PRIVACY_LINK: &str = "Privacy";

pub const GUIDE_PAGE_TITLE: &str = "How to add a views counter to your GitHub profile: u8views";
pub const GUIDE_PAGE_HEADING: &str = "How to add a views counter to your GitHub profile";
pub const GUIDE_PAGE_TEXT: &str = "You need a GitHub account, a public repository named like your username, and one line in its README.md. It takes about two minutes.";
pub const GUIDE_PAGE_DESCRIPTION: &str = "Step by step: create your profile repository, copy the badge code and paste it into README.md. The counter starts as soon as GitHub loads the badge.";

pub const BADGES_TITLE: &str = "Badge styles for your GitHub profile: u8views";
pub const BADGES_HEADING: &str = "Badge styles";
pub const BADGES_TEXT: &str = "Pick a badge and paste its code into your profile README.md. Every style counts views the same way and updates on every load.";
pub const BADGES_DESCRIPTION: &str = "Combined, per-day, per-week, per-month and total views badges for your GitHub profile README, with the code to copy for each.";
pub const BADGES_ONE_NOTE: &str = "Use one badge per README: each badge counts the views itself, so two badges count every visit twice.";
pub const BADGES_GUEST_NOTE: &str =
    "The code is hidden until you log in: it contains your own profile ID.";
pub const BADGES_MORE_LINK: &str = "All badge styles";
pub const BADGE_STYLE_ALL_TITLE: &str = "Combined";
pub const BADGE_STYLE_ALL_TEXT: &str =
    "Views per day, week, month and in total in one badge. The one the guide uses.";
pub const BADGE_STYLE_DAY_TITLE: &str = "Views per day";
pub const BADGE_STYLE_DAY_TEXT: &str = "Views in the last 24 hours.";
pub const BADGE_STYLE_WEEK_TITLE: &str = "Views per week";
pub const BADGE_STYLE_WEEK_TEXT: &str = "Views in the last 7 days.";
pub const BADGE_STYLE_MONTH_TITLE: &str = "Views per month";
pub const BADGE_STYLE_MONTH_TEXT: &str = "Views in the last month.";
pub const BADGE_STYLE_TOTAL_TITLE: &str = "Total views";
pub const BADGE_STYLE_TOTAL_TEXT: &str = "Every view counted since the first one.";
pub const BADGE_STYLE_PIXEL_TITLE: &str = "Invisible pixel";
pub const BADGE_STYLE_PIXEL_TEXT: &str = "A transparent 1\u{d7}1 image: it counts views and shows nothing, for a README that should stay clean. The numbers stay on your u8views page.";
pub const BADGE_EXAMPLE_ALT: &str = "Example of the badge";

pub const FAQ_TITLE: &str = "Questions and answers: u8views";
pub const FAQ_HEADING: &str = "Questions and answers";
pub const FAQ_DESCRIPTION: &str = "How u8views counts GitHub profile views, what it stores, why a counter may show 0, and how to delete your data.";
pub const FAQ_ALL_LINK: &str = "All questions";
pub const HOME_FAQ_HEADING: &str = "Questions";

pub struct FaqItem {
    pub question: &'static str,
    pub answer: &'static str,
    /// a link under the answer: its text and address
    pub link: Option<(&'static str, &'static str)>,
}

/// The first three are also shown on the home page.
pub const FAQ: &[FaqItem] = &[
    FaqItem {
        question: "How does u8views count profile views?",
        answer: "GitHub shows the images of a README through its own proxy. Every time GitHub loads your badge for a visit to your profile, u8views counts one view. Requests from browsers, crawlers and scripts are not counted.",
        link: None,
    },
    FaqItem {
        question: "Does it count unique visitors?",
        answer: "No. It counts loads of the badge, so one person who opens your profile several times can be counted several times. Read the number as how often your profile is looked at, not as how many people looked.",
        link: None,
    },
    FaqItem {
        question: "Can I see who visited my profile?",
        answer: "No. GitHub does not tell us who opens a profile, and we do not try to find out. We store only the number of views per hour.",
        link: None,
    },
    FaqItem {
        question: "Why does my counter show 0 or not grow?",
        answer: "Check that the repository is public and named exactly like your username, that its README.md has the badge code, and that you opened your profile on GitHub after adding it: the first view is counted when GitHub loads the image. When you are logged in, the guide on your u8views page shows which step is missing.",
        link: Some(("Open the guide", "/guide")),
    },
    FaqItem {
        question: "Why did my badge turn into an empty space?",
        answer: "When a profile gets more than 1024 views within one hour, its badge is replaced by an invisible 1\u{d7}1 image until the next hour, to limit traffic. Views are still counted and show on your u8views page.",
        link: None,
    },
    FaqItem {
        question: "What data do you store?",
        answer: "Your public GitHub user ID and username, the number of views per hour, and the page you registered through, if any. We ask GitHub for no permissions. We do not read your email address or your private repositories.",
        link: Some(("Read the privacy page", "/privacy")),
    },
    FaqItem {
        question: "How do I delete my data?",
        answer: "Log in, open your profile and press Delete profile. The profile and the badge are hidden at once, and after 30 days everything we stored about you is erased. If you log in again within 30 days, the profile comes back. Remove the badge from your README yourself: we cannot edit it.",
        link: None,
    },
    FaqItem {
        question: "How do I remove the counter?",
        answer: "Delete the badge line from your README.md. Your u8views profile and its history stay until you delete the profile.",
        link: None,
    },
    FaqItem {
        question: "Why did I get a pull request from u8views?",
        answer: "If you logged in at u8views and your profile README had no counter, we may open one pull request that adds it. It changes one block in README.md and nothing else. Close it, and we will never open another one for you.",
        link: None,
    },
    FaqItem {
        question: "Which Git services are supported?",
        answer: "GitHub only for now.",
        link: None,
    },
    FaqItem {
        question: "Is u8views free and open source?",
        answer: "Yes. It is free to use, and the code is open source under the MIT license.",
        link: Some(("View the code on GitHub", PROJECT_REPO_URL)),
    },
    FaqItem {
        question: "How do I contact you?",
        answer: "Write to support@u8views.com. For questions about your data, write to privacy@u8views.com.",
        link: Some(("Write to support", "mailto:support@u8views.com")),
    },
];

pub const PRIVACY_TITLE: &str = "Privacy: u8views";
pub const PRIVACY_HEADING: &str = "Privacy";
pub const PRIVACY_DESCRIPTION: &str = "What u8views stores about you (your public GitHub ID and username and your view counts), what it does not, and how to delete it.";
pub const PRIVACY_UPDATED: &str = "Last updated: January 2, 2027";
pub const PRIVACY_CONTACT_HEADING: &str = "Questions";
pub const PRIVACY_CONTACT_TEXT: &str = "Questions or requests about your data: write to us. We use your email address only to answer you.";
pub const PRIVACY_EMAIL: &str = "privacy@u8views.com";

pub const PRIVACY: &[(&str, &[&str])] = &[
    (
        "What we store about you",
        &[
            "When you log in with GitHub we store your public GitHub user ID and username. We ask GitHub for no permissions, so we do not see your email address, your private repositories or anything that is not public.",
            "We also store when you registered and last logged in, your earlier usernames (so old links keep working), and the page you registered through, if any.",
            "Our server is in the United States (Chicago) and is run by Vultr, our hosting provider.",
        ],
    ),
    (
        "Views",
        &[
            "For every profile we store how many times its badge was viewed, per hour. We do not store who viewed it, and we do not keep IP addresses or browser details in the database. GitHub loads the badge in a README through its own servers, so we do not see the people who read it.",
            "Like any web server, ours handles the IP address of a request to answer it. We do not link it to a profile, and we keep no log of visits. When a request fails, the error message in the server log can contain the IP address and the browser name; new messages replace the old ones. To limit login attempts, we hold IP addresses in memory only.",
        ],
    ),
    (
        "Your public README",
        &[
            "To show you the next step, we read your public profile repository (username/username) and its README.md. We remember whether the repository exists, the names of its main branch and of the README file, whether the badge is in the README, and when we looked. We read only what anyone can read.",
            "If we open a pull request in your profile repository, we remember its number, its state (open, merged or closed) and the dates.",
        ],
    ),
    (
        "Cookies and your browser",
        &[
            "The cookie u8views_session keeps you logged in (for up to a year), and u8views_oauth lives only while you log in. Your choice of theme and whether you hid the guide stay in your browser and never reach us.",
            "There are no analytics, advertising or tracking scripts on u8views. Profile photos load from GitHub (avatars.githubusercontent.com), so GitHub sees those requests.",
        ],
    ),
    (
        "What is public",
        &[
            "Your username, your GitHub user ID, your profile page, your badge, your view counts and the charts are public: anyone can open them. So are the time you joined and how many people registered through your page. The page of an earlier username leads to the current one. Nothing else about you is public.",
        ],
    ),
    (
        "Deleting your data",
        &[
            "Log in, open your profile and press Delete profile. The profile and the badge are hidden at once. After 30 days everything we stored about you is erased: the profile, the earlier usernames, the counts and charts, the referral links, the sessions, the README checks and the pull request records. Logging in again within 30 days brings the profile back.",
            "We make no regular backups. Before an update we copy the database, only to undo the update if it fails. An erased profile can remain in such a copy until we delete the copy.",
            "If you cannot log in, write to privacy@u8views.com. We will ask you to show that the GitHub account is yours, and then delete the profile for you.",
        ],
    ),
];

// --- /api: the public JSON endpoints ---
pub const FOOTER_API_LINK: &str = "API";
pub const API_TITLE: &str = "Views API for GitHub profiles: u8views";
pub const API_HEADING: &str = "API";
pub const API_DESCRIPTION: &str = "Free JSON endpoints with the views of a GitHub profile: counters for the day, week, month and total, and the hourly series.";
pub const API_TEXT: &str = "Everything u8views shows is also available as JSON. No key, no sign-in; the data is the public data of the profile. A profile is addressed by its GitHub user ID, the number in the badge code.";
pub const API_GUEST_NOTE: &str = "The request URLs contain your profile ID, so they are hidden until you sign in. The responses below are samples; once you sign in they show your own data.";
pub const API_ERROR_NOTE: &str =
    "An unknown or hidden profile answers 404 with {\"error_message\": \"...\"}.";
pub const API_COUNT_NOTE: &str = "Reading this endpoint from a browser or a script does not count a view; only a request that comes through GitHub's image proxy does.";
pub const API_COUNT_TITLE: &str = "Views counters";
pub const API_COUNT_TEXT: &str = "Views for the last day, week and month, and in total.";
pub const API_COUNT_EXAMPLE: &str =
    "{\"day_count\": 17, \"week_count\": 328, \"month_count\": 986, \"total_count\": 48656}";
pub const API_STATS_TITLE: &str = "Hourly series";
pub const API_STATS_TEXT: &str = "Views per hour for the last calendar month, empty hours as 0. time is Unix time of the hour in seconds.";
pub const API_STATS_EXAMPLE: &str =
    "[{\"time\": 1796000000, \"count\": 3}, {\"time\": 1796003600, \"count\": 0}]";
pub const API_REFERRALS_TITLE: &str = "Referrals per day";
pub const API_REFERRALS_TEXT: &str =
    "Profiles that signed up through the page of this profile, per day.";
pub const API_REFERRALS_EXAMPLE: &str =
    "[{\"time\": 1796000000, \"count\": 0}, {\"time\": 1796086400, \"count\": 2}]";
pub const API_USERS_TITLE: &str = "New profiles per day";
pub const API_USERS_TEXT: &str =
    "Profiles registered on u8views per day. It is the data of the chart on the statistics page.";
pub const API_RESPONSE: &str = "Response";
pub const API_REQUEST: &str = "Request";

pub const OG_IMAGE_ALT: &str = "u8views: a profile views counter for your GitHub README";
