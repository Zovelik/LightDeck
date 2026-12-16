// LightDeck's website: language, screenshot theme, links to the latest release,
// reveal on scroll, and the screenshot viewer. No dependencies.
(function () {
  "use strict";
  var REPO = "Zovelik/LightDeck";
  var root = document.documentElement;
  root.classList.add("js");

  function store(key, value) {
    try {
      if (value === undefined) return localStorage.getItem(key);
      localStorage.setItem(key, value);
    } catch (e) { return null; }
  }

  // Language: ?lang=, then the last choice, then the browser's.
  var query = new URLSearchParams(location.search).get("lang");
  var lang = query === "fr" || query === "en" ? query
    : store("lang") || ((navigator.language || "en").toLowerCase().indexOf("fr") === 0 ? "fr" : "en");
  var theme = store("shots") === "light" ? "light" : "dark";

  var english = {
    title: document.title,
    description: document.querySelector('meta[name="description"]').content
  };
  var texts = document.querySelectorAll("[data-i18n]");
  texts.forEach(function (el) { el.dataset.en = el.innerHTML; });
  var alts = document.querySelectorAll("[data-i18n-alt]");
  alts.forEach(function (el) { el.dataset.enAlt = el.alt; });

  function shots() {
    document.querySelectorAll("img[data-shot]").forEach(function (img) {
      img.src = "shots/" + lang + "/" + img.dataset.shot + "-" + theme + ".webp";
    });
  }

  function pressed(selector, attr, value) {
    document.querySelectorAll(selector).forEach(function (b) {
      b.setAttribute("aria-pressed", String(b.dataset[attr] === value));
    });
  }

  function apply() {
    var fr = lang === "fr" ? window.LIGHTDECK_FR || {} : null;
    root.lang = lang;
    texts.forEach(function (el) {
      el.innerHTML = fr && fr[el.dataset.i18n] ? fr[el.dataset.i18n] : el.dataset.en;
    });
    alts.forEach(function (el) {
      el.alt = fr && fr[el.dataset.i18nAlt] ? fr[el.dataset.i18nAlt] : el.dataset.enAlt;
    });
    document.title = fr ? fr.title : english.title;
    document.querySelector('meta[name="description"]').content = fr ? fr.description : english.description;
    pressed("[data-lang]", "lang", lang);
    pressed("[data-theme]", "theme", theme);
    shots();
  }

  document.querySelectorAll("[data-lang]").forEach(function (b) {
    b.addEventListener("click", function () {
      lang = b.dataset.lang;
      store("lang", lang);
      apply();
    });
  });
  document.querySelectorAll("[data-theme]").forEach(function (b) {
    b.addEventListener("click", function () {
      theme = b.dataset.theme;
      store("shots", theme);
      apply();
    });
  });
  apply();

  // The latest release: its version and a direct link to each file. Without an
  // answer the links stay on the release page.
  var kinds = {
    msi: /\.msi$/i,
    zip: /portable\.zip$/i,
    appimage: /\.AppImage$/i,
    tar: /linux\.tar\.gz$/i,
    sums: /^SHA256SUMS/i,
    src: /-src\.tar\.gz$/i
  };
  function release(r) {
    if (!r || !r.tag_name) return;
    var version = r.tag_name.replace(/^v/, "");
    document.querySelectorAll("[data-version]").forEach(function (el) { el.textContent = version; });
    document.querySelectorAll("[data-release]").forEach(function (a) { a.href = r.html_url; });
    (r.assets || []).forEach(function (asset) {
      Object.keys(kinds).forEach(function (kind) {
        if (!kinds[kind].test(asset.name)) return;
        document.querySelectorAll('[data-asset="' + kind + '"]').forEach(function (a) {
          a.href = asset.browser_download_url;
        });
        document.querySelectorAll('[data-name="' + kind + '"]').forEach(function (c) {
          c.textContent = asset.name;
        });
      });
    });
  }
  var cached = null;
  try { cached = JSON.parse(sessionStorage.getItem("release")); } catch (e) { cached = null; }
  if (cached) {
    release(cached);
  } else if (window.fetch) {
    fetch("https://api.github.com/repos/" + REPO + "/releases/latest", {
      headers: { Accept: "application/vnd.github+json" }
    })
      .then(function (res) { return res.ok ? res.json() : null; })
      .then(function (r) {
        if (!r) return;
        var slim = {
          tag_name: r.tag_name,
          html_url: r.html_url,
          assets: (r.assets || []).map(function (a) {
            return { name: a.name, browser_download_url: a.browser_download_url };
          })
        };
        try { sessionStorage.setItem("release", JSON.stringify(slim)); } catch (e) { /* private mode */ }
        release(slim);
      })
      .catch(function () { /* offline or rate-limited: keep the release page */ });
  }

  // Reveal on scroll.
  var parts = document.querySelectorAll(".feature, .card, .dl");
  if ("IntersectionObserver" in window) {
    var seen = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (e.isIntersecting) {
          e.target.classList.add("seen");
          seen.unobserve(e.target);
        }
      });
    }, { rootMargin: "0px 0px -8% 0px" });
    parts.forEach(function (p) { seen.observe(p); });
  } else {
    parts.forEach(function (p) { p.classList.add("seen"); });
  }

  // The screenshot viewer.
  var box = document.querySelector(".lightbox");
  if (box && box.showModal) {
    var big = box.querySelector("img");
    document.querySelectorAll(".frame img, .float img").forEach(function (img) {
      img.addEventListener("click", function () {
        big.src = img.src;
        big.alt = img.alt;
        box.showModal();
      });
    });
    box.addEventListener("click", function (e) {
      if (e.target === box || e.target === big) box.close();
    });
  }
})();
