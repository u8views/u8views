// Loaded in <head> before the stylesheet paints, so the saved theme is applied without a flash.
// No saved choice: no attribute, the page follows the system theme (prefers-color-scheme).
(function () {
  try {
    var saved = localStorage.getItem("u8views_theme");
    if (saved === "light" || saved === "dark") {
      document.documentElement.setAttribute("data-theme", saved);
    }
  } catch (e) {
    // storage blocked: stay on the system theme
  }
})();
