// Theme switcher: system -> light -> dark -> system. The button is hidden in the HTML and shown here, so without
// JavaScript the page simply follows the system theme. Labels come from data-* attributes (all text is rendered by the server).
(function () {
  var button = document.getElementById("theme-toggle");
  if (!button) {
    return;
  }
  var order = ["system", "light", "dark"];
  var root = document.documentElement;

  function current() {
    var value = root.getAttribute("data-theme");
    return value === "light" || value === "dark" ? value : "system";
  }

  function show() {
    var mode = current();
    button.textContent = button.getAttribute("data-label-" + mode);
    button.setAttribute("aria-label", button.getAttribute("data-title") + ": " + button.textContent);
  }

  button.addEventListener("click", function () {
    var next = order[(order.indexOf(current()) + 1) % order.length];
    if (next === "system") {
      root.removeAttribute("data-theme");
    } else {
      root.setAttribute("data-theme", next);
    }
    try {
      if (next === "system") {
        localStorage.removeItem("u8views_theme");
      } else {
        localStorage.setItem("u8views_theme", next);
      }
    } catch (e) {
      // storage blocked: the choice lasts until the page is closed
    }
    show();
  });

  button.hidden = false;
  show();
})();
