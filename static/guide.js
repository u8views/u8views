// Main page: hide/show the guide, copy the badge code (the steps are marked done by the server, from the README check).
(function () {
  var guide = document.querySelector(".js-guide");
  var toggleButton = document.querySelector(".js-guide-toggle-button");
  var state = document.querySelector(".js-guide-visibility-state");

  if (guide && toggleButton && state) {
    // The server folds the steps (data-collapsed) when everything works; then the visitor's own choice, saved only by a click, wins.
    // In every other stage the steps start open, whatever was chosen before.
    var key = "guide_choice";
    var collapsed = guide.hasAttribute("data-collapsed");
    var hidden = collapsed;
    if (collapsed) {
      try {
        var saved = localStorage.getItem(key);
        if (saved === "open" || saved === "folded") {
          hidden = saved === "folded";
        }
      } catch (e) {
        // storage blocked: the server's default stands
      }
    }
    var apply = function () {
      guide.classList.toggle("is-hidden", hidden);
      state.classList.toggle("is-open", hidden);
    };
    apply();
    toggleButton.addEventListener("click", function () {
      hidden = !hidden;
      apply();
      try {
        localStorage.setItem(key, hidden ? "folded" : "open");
      } catch (e) {
        // storage blocked: the choice lasts until the page is closed
      }
    });
  }

  document.querySelectorAll(".js-copy-code-button").forEach(function (button) {
    button.addEventListener("click", function () {
      var check = button.querySelector(".js-copy-code-check");
      var done = button.querySelector(".js-copy-code-done");
      var code = button.parentElement.querySelector(".js-code-for-copy");
      if (!check || !done || !code) {
        return;
      }
      button.classList.add("is-copied");
      navigator.clipboard.writeText(code.innerText.trim()).catch(function () {
        // clipboard not allowed: nothing to do
      });
      setTimeout(function () {
        button.classList.remove("is-copied");
      }, 2000);
    });
  });
})();
