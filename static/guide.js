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
      toggleButton.setAttribute("aria-expanded", String(!hidden));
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

  // says "Copied" to a screen reader, which does not see the check mark
  var status = document.querySelector(".js-copy-status");

  document.querySelectorAll(".js-copy-code-button").forEach(function (button) {
    button.addEventListener("click", function () {
      var check = button.querySelector(".js-copy-code-check");
      var done = button.querySelector(".js-copy-code-done");
      var code = button.parentElement.querySelector(".js-code-for-copy");
      // no clipboard (an old browser, a page without HTTPS): the code can still be selected by hand
      if (!check || !done || !code || !navigator.clipboard) {
        return;
      }
      navigator.clipboard.writeText(code.innerText.trim()).then(
        function () {
          button.classList.add("is-copied");
          if (status) {
            status.textContent = status.dataset.copied;
          }
          setTimeout(function () {
            button.classList.remove("is-copied");
            if (status) {
              // empty again, so the next copy is a change too
              status.textContent = "";
            }
          }, 2000);
        },
        function () {
          // the browser refused: the check mark would be a lie
        },
      );
    });
  });
})();
