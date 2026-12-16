const button = document.querySelector("button");
const hint = document.getElementById("hint");

button.hidden = false;
hint.hidden = true;
button.addEventListener("click", () => {
  window.close();
  // Browsers may refuse to close a tab that has navigated through sign-in.
  button.hidden = true;
  hint.hidden = false;
});

if (location.search || location.hash) {
  history.replaceState(null, "", location.pathname);
}
