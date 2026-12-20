(() => {
  const composer = document.querySelector("#input");
  const account = document.querySelector(".setup-tile[data-service=chatgpt]");
  const visible = node => node && node.getBoundingClientRect().width > 12 && node.getBoundingClientRect().height > 12;
  if (!visible(account) || !visible(composer) || !visible(document.querySelector("#send"))) return false;
  if (composer.value || composer.disabled || composer.readOnly) return false;
  // This is an isolated first launch. Never submit a prompt or initiate sign-in.
  const sample = "桌面输入 · café";
  composer.focus();
  composer.setRangeText(sample);
  composer.dispatchEvent(new Event("input", { bubbles: true }));
  const ok = composer.value === sample && document.activeElement === composer &&
    document.body.scrollWidth <= innerWidth;
  composer.value = "";
  composer.dispatchEvent(new Event("input", { bubbles: true }));
  return ok;
})()
