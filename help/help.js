/* Scan Master Help - display settings: colours, text size, font and spacing for different
   needs (low vision, dyslexia, light sensitivity, high contrast). The choices are kept in the
   browser (localStorage) and applied to every help page before it is drawn.
   A link can also carry them: index.html?preset=low-vision */
(function () {
  "use strict";
  var KEY = "scanmaster-help-display";
  var DEFAULTS = { theme: "auto", size: "100", font: "standard", spacing: "normal", underline: "no" };
  var PRESETS = {
    standard: { theme: "auto", size: "100", font: "standard", spacing: "normal", underline: "no" },
    "low-vision": { theme: "contrast-dark", size: "150", font: "large-print", spacing: "wide", underline: "yes" },
    dyslexia: { theme: "cream", size: "115", font: "dyslexia", spacing: "wide", underline: "yes" },
    "light-sensitivity": { theme: "dark", size: "100", font: "standard", spacing: "normal", underline: "no" },
    "high-contrast": { theme: "contrast-light", size: "115", font: "standard", spacing: "normal", underline: "yes" }
  };
  var root = document.documentElement;

  function load() {
    var s = {};
    try { s = JSON.parse(localStorage.getItem(KEY) || "{}") || {}; } catch (e) { s = {}; }
    var out = {};
    for (var k in DEFAULTS) { out[k] = s[k] || DEFAULTS[k]; }
    // A preset in the address (?preset=dyslexia) wins, and is kept.
    var m = /[?&]preset=([a-z-]+)/.exec(location.search);
    if (m && PRESETS[m[1]]) { out = copy(PRESETS[m[1]]); save(out); }
    return out;
  }
  function copy(o) { var c = {}; for (var k in o) { c[k] = o[k]; } return c; }
  function save(s) { try { localStorage.setItem(KEY, JSON.stringify(s)); } catch (e) { /* private window: this page only */ } }
  function apply(s) {
    root.setAttribute("data-theme", s.theme);
    root.setAttribute("data-font", s.font);
    root.setAttribute("data-spacing", s.spacing);
    root.setAttribute("data-underline", s.underline);
    root.style.fontSize = s.size + "%";
  }
  function presetOf(s) {
    for (var name in PRESETS) {
      var p = PRESETS[name], same = true;
      for (var k in p) { if (p[k] !== s[k]) { same = false; break; } }
      if (same) { return name; }
    }
    return "custom";
  }

  var settings = load();
  apply(settings); // before the page is drawn: no flash of the default look

  function option(value, text) { var o = document.createElement("option"); o.value = value; o.textContent = text; return o; }
  function field(id, label, control) {
    var div = document.createElement("div");
    div.className = "display-field";
    var l = document.createElement("label");
    l.htmlFor = id;
    l.textContent = label;
    control.id = id;
    div.appendChild(l);
    div.appendChild(control);
    return div;
  }
  function select(choices) {
    var s = document.createElement("select");
    for (var i = 0; i < choices.length; i++) { s.appendChild(option(choices[i][0], choices[i][1])); }
    return s;
  }
  function checkbox(id, label) {
    var div = document.createElement("div");
    div.className = "display-field display-check";
    var c = document.createElement("input");
    c.type = "checkbox";
    c.id = id;
    var l = document.createElement("label");
    l.htmlFor = id;
    l.textContent = label;
    div.appendChild(c);
    div.appendChild(l);
    return { div: div, box: c };
  }

  function build() {
    var nav = document.querySelector(".site-header nav ul");
    if (!nav) { return; }
    var li = document.createElement("li");
    var button = document.createElement("button");
    button.type = "button";
    button.className = "display-button";
    button.textContent = "Display settings";
    button.setAttribute("aria-expanded", "false");
    button.setAttribute("aria-controls", "display-panel");
    li.appendChild(button);
    nav.appendChild(li);

    var panel = document.createElement("section");
    panel.id = "display-panel";
    panel.className = "display-panel";
    panel.hidden = true;
    panel.setAttribute("aria-labelledby", "display-heading");
    var inner = document.createElement("div");
    inner.className = "inner";
    var h = document.createElement("h2");
    h.id = "display-heading";
    h.textContent = "Display settings";
    h.tabIndex = -1;
    inner.appendChild(h);
    var intro = document.createElement("p");
    intro.textContent = "Choose a setting for your needs, or set each part yourself. Your choices are kept for every help page.";
    inner.appendChild(intro);

    var preset = select([
      ["standard", "Standard"], ["low-vision", "Low vision: large text, high contrast"],
      ["dyslexia", "Dyslexia: readable font, cream background, wide spacing"],
      ["light-sensitivity", "Light sensitivity: dark colours"], ["high-contrast", "High contrast: black on white"],
      ["custom", "Custom"]
    ]);
    var theme = select([
      ["auto", "Automatic (follows Windows)"], ["light", "Light"], ["dark", "Dark"],
      ["contrast-dark", "High contrast: white and yellow on black"], ["contrast-light", "High contrast: black on white"],
      ["cream", "Cream (soft background)"]
    ]);
    var size = select([["100", "100%"], ["115", "115%"], ["130", "130%"], ["150", "150%"], ["175", "175%"], ["200", "200%"]]);
    var font = select([
      ["standard", "Standard (Segoe UI)"], ["large-print", "Large print (Verdana)"],
      ["dyslexia", "Dyslexia-friendly (Comic Sans)"], ["serif", "Serif (Georgia)"]
    ]);
    var spacing = checkbox("display-spacing", "Wider line, letter and word spacing");
    var underline = checkbox("display-underline", "Always underline links");

    var grid = document.createElement("div");
    grid.className = "display-grid";
    grid.appendChild(field("display-preset", "Settings for", preset));
    grid.appendChild(field("display-theme", "Colours", theme));
    grid.appendChild(field("display-size", "Text size", size));
    grid.appendChild(field("display-font", "Font", font));
    grid.appendChild(spacing.div);
    grid.appendChild(underline.div);
    inner.appendChild(grid);

    var actions = document.createElement("div");
    actions.className = "display-actions";
    var reset = document.createElement("button");
    reset.type = "button";
    reset.textContent = "Reset to standard";
    var close = document.createElement("button");
    close.type = "button";
    close.textContent = "Close";
    actions.appendChild(reset);
    actions.appendChild(close);
    inner.appendChild(actions);

    var status = document.createElement("p");
    status.className = "display-status";
    status.setAttribute("role", "status");
    inner.appendChild(status);
    panel.appendChild(inner);
    var header = document.querySelector(".site-header");
    header.parentNode.insertBefore(panel, header.nextSibling);

    function show() {
      preset.value = presetOf(settings);
      theme.value = settings.theme;
      size.value = settings.size;
      font.value = settings.font;
      spacing.box.checked = settings.spacing === "wide";
      underline.box.checked = settings.underline === "yes";
    }
    function changed(message) {
      apply(settings);
      save(settings);
      show();
      status.textContent = message;
    }
    function open(yes) {
      panel.hidden = !yes;
      button.setAttribute("aria-expanded", yes ? "true" : "false");
      if (yes) { show(); status.textContent = ""; h.focus(); } else { button.focus(); }
    }
    button.addEventListener("click", function () { open(panel.hidden); });
    close.addEventListener("click", function () { open(false); });
    panel.addEventListener("keydown", function (e) { if (e.key === "Escape") { open(false); } });
    preset.addEventListener("change", function () {
      if (PRESETS[preset.value]) { settings = copy(PRESETS[preset.value]); changed("Settings for " + preset.options[preset.selectedIndex].text + " applied."); }
    });
    theme.addEventListener("change", function () { settings.theme = theme.value; changed("Colours: " + theme.options[theme.selectedIndex].text + "."); });
    size.addEventListener("change", function () { settings.size = size.value; changed("Text size " + size.value + "%."); });
    font.addEventListener("change", function () { settings.font = font.value; changed("Font: " + font.options[font.selectedIndex].text + "."); });
    spacing.box.addEventListener("change", function () { settings.spacing = spacing.box.checked ? "wide" : "normal"; changed(spacing.box.checked ? "Wider spacing on." : "Wider spacing off."); });
    underline.box.addEventListener("change", function () { settings.underline = underline.box.checked ? "yes" : "no"; changed(underline.box.checked ? "Links underlined." : "Links underlined only where they are in text."); });
    reset.addEventListener("click", function () { settings = copy(DEFAULTS); changed("Reset to the standard settings."); });
    show();
    // A link to #display-settings opens the panel.
    if (location.hash === "#display-settings") { open(true); }
    window.addEventListener("hashchange", function () { if (location.hash === "#display-settings") { open(true); } });
  }

  if (document.readyState === "loading") { document.addEventListener("DOMContentLoaded", build); } else { build(); }
})();
