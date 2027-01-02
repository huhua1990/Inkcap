/* Inkcap Landing Page Interactions & Release Auto-Sync */
(function () {
  const REPO = 'huhua1990/Inkcap';
  const CACHE_TTL_MS = 30 * 60 * 1000;
  const FETCH_TIMEOUT_MS = 4000;

  const FALLBACK_RELEASE = {
    tag: 'v1.10.0',
    version: '1.10.0',
    htmlUrl: 'https://github.com/' + REPO + '/releases/tag/v1.10.0',
    assets: null,
    isLive: false,
  };

  const CACHE_KEY = 'inkcap-latest-release-' + FALLBACK_RELEASE.tag;

  function buildAssetUrls(tag) {
    const ver = tag.replace(/^v/, '');
    const base = 'https://github.com/' + REPO + '/releases/download/' + tag;
    return {
      macArmBase: base + '/Inkcap-' + ver + '-arm64.dmg',
      macArmFull: base + '/Inkcap-' + ver + '-full-arm64.dmg',
      macUniBase: base + '/Inkcap-' + ver + '-universal.dmg',
      macUniFull: base + '/Inkcap-' + ver + '-full-universal.dmg',
      winExeBase: base + '/Inkcap-' + ver + '-windows-x64-setup.exe',
      winExeFull: base + '/Inkcap-' + ver + '-full-windows-x64-setup.exe',
      winZipBase: base + '/Inkcap-' + ver + '-windows-x64.zip',
      winZipFull: base + '/Inkcap-' + ver + '-full-windows-x64.zip',
      checksums: base + '/SHA256SUMS.txt',
    };
  }

  function mapReleaseAssets(tag, apiAssets) {
    const urls = buildAssetUrls(tag);
    if (!Array.isArray(apiAssets)) return urls;

    const matchers = {
      macArmBase: /-arm64\.dmg$/i,
      macArmFull: /-full-arm64\.dmg$/i,
      macUniBase: /-universal\.dmg$/i,
      macUniFull: /-full-universal\.dmg$/i,
      winExeBase: /-windows-x64-setup\.exe$/i,
      winExeFull: /-full-windows-x64-setup\.exe$/i,
      winZipBase: /-windows-x64\.zip$/i,
      winZipFull: /-full-windows-x64\.zip$/i,
      checksums: /^SHA256SUMS\.txt$/i,
    };

    Object.keys(matchers).forEach(function (key) {
      const re = matchers[key];
      const found = apiAssets.find(function (asset) {
        if (!asset || !asset.name || !asset.browser_download_url) return false;
        if (key === 'macArmBase' || key === 'macUniBase' || key === 'winExeBase' || key === 'winZipBase') {
          if (/-full-/i.test(asset.name)) return false;
        }
        return re.test(asset.name);
      });
      if (found) {
        urls[key] = found.browser_download_url;
      }
    });

    return urls;
  }

  function detectOS() {
    const uaDataPlatform = (navigator.userAgentData && navigator.userAgentData.platform) ? navigator.userAgentData.platform : '';
    const ua = navigator.userAgent || '';
    const combined = (uaDataPlatform + ' ' + ua).toLowerCase();
    if (/iphone|ipad|ipod|android/.test(combined)) return 'other';
    if (/mac|darwin/.test(combined)) return 'mac';
    if (/win/.test(combined)) return 'win';
    return 'other';
  }

  const i18n = window.INKCAP_I18N;
  const detectedOS = detectOS();
  let currentRelease = Object.assign({}, FALLBACK_RELEASE, {
    assets: buildAssetUrls(FALLBACK_RELEASE.tag),
  });

  function applyReleaseToUI() {
    const verText = currentRelease.tag;
    const urls = currentRelease.assets || buildAssetUrls(verText);

    document.querySelectorAll('[data-release-version]').forEach(function (el) {
      el.textContent = verText;
    });

    document.querySelectorAll('[data-release-url]').forEach(function (el) {
      el.setAttribute('href', currentRelease.htmlUrl);
    });

    document.querySelectorAll('[data-asset-key]').forEach(function (el) {
      const key = el.getAttribute('data-asset-key');
      if (urls[key]) {
        el.setAttribute('href', urls[key]);
      }
    });

    const syncNote = document.getElementById('release-sync-note');
    if (syncNote && i18n) {
      syncNote.textContent = currentRelease.isLive ? i18n.t('download.syncLive') : i18n.t('download.syncFallback');
    }

    // Hero primary CTA & detected card highlight
    const heroBtn = document.getElementById('hero-download-btn');
    const heroLabel = document.getElementById('hero-download-label');
    const heroNote = document.getElementById('hero-download-note');
    const macCard = document.getElementById('dl-card-mac');
    const winCard = document.getElementById('dl-card-win');
    const macPill = document.getElementById('detected-mac');
    const winPill = document.getElementById('detected-win');

    if (macCard) macCard.classList.toggle('is-detected', detectedOS === 'mac');
    if (winCard) winCard.classList.toggle('is-detected', detectedOS === 'win');
    if (macPill) macPill.hidden = detectedOS !== 'mac';
    if (winPill) winPill.hidden = detectedOS !== 'win';

    if (!heroBtn || !heroLabel || !heroNote || !i18n) return;

    if (detectedOS === 'mac') {
      heroBtn.setAttribute('href', urls.macArmFull);
      heroBtn.setAttribute('target', '_blank');
      heroBtn.setAttribute('rel', 'noopener noreferrer');
      heroLabel.textContent = i18n.t('hero.downloadMac');
      heroNote.textContent = i18n.t('hero.noteMac', { ver: verText });
    } else if (detectedOS === 'win') {
      heroBtn.setAttribute('href', urls.winExeFull);
      heroBtn.setAttribute('target', '_blank');
      heroBtn.setAttribute('rel', 'noopener noreferrer');
      heroLabel.textContent = i18n.t('hero.downloadWin');
      heroNote.textContent = i18n.t('hero.noteWin', { ver: verText });
    } else {
      heroBtn.setAttribute('href', '#download');
      heroBtn.removeAttribute('target');
      heroBtn.removeAttribute('rel');
      heroLabel.textContent = i18n.t('hero.downloadOther');
      heroNote.textContent = i18n.t('hero.noteOther', { ver: verText });
    }
  }

  function loadCachedRelease() {
    try {
      const raw = sessionStorage.getItem(CACHE_KEY);
      if (!raw) return null;
      const parsed = JSON.parse(raw);
      if (!parsed || !parsed.timestamp || !parsed.data) return null;
      if (Date.now() - parsed.timestamp > CACHE_TTL_MS) return null;
      return parsed.data;
    } catch (e) {
      return null;
    }
  }

  function saveCachedRelease(data) {
    try {
      sessionStorage.setItem(CACHE_KEY, JSON.stringify({
        timestamp: Date.now(),
        data: data,
      }));
    } catch (e) {
      // Ignore storage quota errors
    }
  }

  function fetchLatestRelease() {
    const cached = loadCachedRelease();
    if (cached && cached.tag) {
      currentRelease = Object.assign({}, cached, { isLive: true });
      applyReleaseToUI();
      return;
    }

    if (typeof window.fetch !== 'function' || typeof window.AbortController !== 'function') {
      return;
    }

    const controller = new AbortController();
    const timer = window.setTimeout(function () {
      controller.abort();
    }, FETCH_TIMEOUT_MS);

    fetch('https://api.github.com/repos/' + REPO + '/releases/latest', {
      signal: controller.signal,
      headers: { Accept: 'application/vnd.github+json' },
    })
      .then(function (res) {
        if (!res.ok) throw new Error('HTTP ' + res.status);
        return res.json();
      })
      .then(function (json) {
        if (!json || !json.tag_name) return;
        const tag = String(json.tag_name);
        const mapped = {
          tag: tag,
          version: tag.replace(/^v/, ''),
          htmlUrl: json.html_url || ('https://github.com/' + REPO + '/releases/tag/' + tag),
          assets: mapReleaseAssets(tag, json.assets),
        };
        saveCachedRelease(mapped);
        currentRelease = Object.assign({}, mapped, { isLive: true });
        applyReleaseToUI();
      })
      .catch(function () {
        // Silently stay on static fallback release
      })
      .finally(function () {
        window.clearTimeout(timer);
      });
  }

  // Theme toggle
  function initTheme() {
    const btn = document.getElementById('theme-toggle');
    if (!btn) return;
    btn.addEventListener('click', function () {
      const current = document.documentElement.getAttribute('data-theme') === 'dark' ? 'dark' : 'light';
      const next = current === 'dark' ? 'light' : 'dark';
      document.documentElement.setAttribute('data-theme', next);
      try {
        localStorage.setItem('inkcap-theme', next);
      } catch (e) {
        // Ignore storage errors
      }
    });
  }

  // Language toggle
  function initLanguage() {
    if (!i18n) return;
    const initialLang = document.documentElement.getAttribute('data-lang') === 'en' ? 'en' : 'zh-CN';
    i18n.applyLanguage(initialLang, false);

    const btn = document.getElementById('lang-toggle');
    if (btn) {
      btn.addEventListener('click', function () {
        const next = i18n.getLang() === 'zh-CN' ? 'en' : 'zh-CN';
        i18n.applyLanguage(next, true);
        try {
          const url = new URL(window.location.href);
          url.searchParams.set('lang', next === 'en' ? 'en' : 'zh');
          window.history.replaceState(null, '', url.toString());
        } catch (e) {
          // Ignore file:// URL update failures
        }
      });
    }

    window.addEventListener('inkcap:langchange', function () {
      applyReleaseToUI();
    });
  }

  // Mobile navigation
  function initMobileMenu() {
    const toggle = document.getElementById('mobile-menu-toggle');
    const nav = document.getElementById('nav-links');
    if (!toggle || !nav) return;

    function closeMenu() {
      nav.classList.remove('is-open');
      toggle.setAttribute('aria-expanded', 'false');
    }

    toggle.addEventListener('click', function () {
      const isOpen = nav.classList.toggle('is-open');
      toggle.setAttribute('aria-expanded', isOpen ? 'true' : 'false');
    });

    nav.querySelectorAll('a').forEach(function (link) {
      link.addEventListener('click', closeMenu);
    });

    document.addEventListener('keydown', function (e) {
      if (e.key === 'Escape' && nav.classList.contains('is-open')) {
        closeMenu();
        toggle.focus();
      }
    });
  }

  // Feature tabs + subshot switcher
  function initTabs() {
    const tabButtons = Array.prototype.slice.call(document.querySelectorAll('.tab-btn[role="tab"]'));
    const panels = Array.prototype.slice.call(document.querySelectorAll('.feature-panel[role="tabpanel"]'));

    function activateTab(btn, shouldFocus) {
      const targetId = btn.getAttribute('aria-controls');
      tabButtons.forEach(function (other) {
        const active = other === btn;
        other.classList.toggle('is-active', active);
        other.setAttribute('aria-selected', active ? 'true' : 'false');
        other.setAttribute('tabindex', active ? '0' : '-1');
      });
      panels.forEach(function (panel) {
        const active = panel.id === targetId;
        panel.classList.toggle('is-active', active);
        panel.hidden = !active;
      });
      if (shouldFocus) btn.focus();
    }

    tabButtons.forEach(function (btn, idx) {
      btn.addEventListener('click', function () {
        activateTab(btn, false);
      });
      btn.addEventListener('keydown', function (e) {
        let nextIdx = -1;
        if (e.key === 'ArrowRight') nextIdx = (idx + 1) % tabButtons.length;
        if (e.key === 'ArrowLeft') nextIdx = (idx - 1 + tabButtons.length) % tabButtons.length;
        if (e.key === 'Home') nextIdx = 0;
        if (e.key === 'End') nextIdx = tabButtons.length - 1;
        if (nextIdx >= 0) {
          e.preventDefault();
          activateTab(tabButtons[nextIdx], true);
        }
      });
    });

    // Capture tab subshot switcher (select.png / annotate.png)
    const subButtons = Array.prototype.slice.call(document.querySelectorAll('.subshot-btn'));
    subButtons.forEach(function (btn) {
      btn.addEventListener('click', function () {
        subButtons.forEach(function (b) { b.classList.toggle('is-active', b === btn); });
        const imgId = btn.getAttribute('data-target-img');
        const img = document.getElementById(imgId);
        const trigger = document.getElementById('capture-preview-trigger');
        const src = btn.getAttribute('data-target-src');
        const w = btn.getAttribute('data-target-w');
        const h = btn.getAttribute('data-target-h');
        const altKey = btn.getAttribute('data-target-alt-key');
        const captionKey = btn.getAttribute('data-target-caption-key');
        if (img && src) {
          img.setAttribute('src', src);
          if (w) img.setAttribute('width', w);
          if (h) img.setAttribute('height', h);
          if (altKey && i18n) {
            img.setAttribute('data-i18n-alt', altKey);
            img.setAttribute('alt', i18n.t(altKey));
          }
        }
        if (trigger && src) {
          trigger.setAttribute('data-lightbox-src', src);
          if (captionKey) trigger.setAttribute('data-lightbox-caption-key', captionKey);
        }
      });
    });
  }

  // Lightbox modal
  function initLightbox() {
    const lightbox = document.getElementById('lightbox');
    const lbImg = document.getElementById('lightbox-img');
    const lbCaption = document.getElementById('lightbox-caption');
    const closeBtn = document.getElementById('lightbox-close');
    const prevBtn = document.getElementById('lightbox-prev');
    const nextBtn = document.getElementById('lightbox-next');
    if (!lightbox || !lbImg || !lbCaption) return;

    const GALLERY = [
      { src: './assets/annotate.png', captionKey: 'img.annotate' },
      { src: './assets/select.png', captionKey: 'img.select' },
      { src: './assets/assistant.png', captionKey: 'img.assistant' },
      { src: './assets/recorder.png', captionKey: 'img.recorder' },
      { src: './assets/clipboard.png', captionKey: 'img.clipboard' },
      { src: './assets/share.png', captionKey: 'img.share' },
    ];

    let activeIndex = 0;
    let lastFocus = null;

    function showSlide(index) {
      activeIndex = (index + GALLERY.length) % GALLERY.length;
      const item = GALLERY[activeIndex];
      lbImg.setAttribute('src', item.src);
      const caption = i18n ? i18n.t(item.captionKey) : '';
      lbImg.setAttribute('alt', caption);
      lbCaption.textContent = caption;
    }

    function openLightbox(src, triggerEl) {
      const idx = GALLERY.findIndex(function (item) { return item.src === src; });
      lastFocus = triggerEl || document.activeElement;
      showSlide(idx >= 0 ? idx : 0);
      lightbox.hidden = false;
      document.body.classList.add('modal-open');
      if (closeBtn) closeBtn.focus();
    }

    function closeLightbox() {
      lightbox.hidden = true;
      document.body.classList.remove('modal-open');
      if (lastFocus && typeof lastFocus.focus === 'function') {
        lastFocus.focus();
      }
    }

    document.querySelectorAll('[data-lightbox-src]').forEach(function (trigger) {
      trigger.addEventListener('click', function () {
        openLightbox(trigger.getAttribute('data-lightbox-src'), trigger);
      });
    });

    if (closeBtn) closeBtn.addEventListener('click', closeLightbox);
    if (prevBtn) prevBtn.addEventListener('click', function () { showSlide(activeIndex - 1); });
    if (nextBtn) nextBtn.addEventListener('click', function () { showSlide(activeIndex + 1); });

    lightbox.querySelectorAll('[data-lightbox-close]').forEach(function (el) {
      el.addEventListener('click', closeLightbox);
    });

    document.addEventListener('keydown', function (e) {
      if (lightbox.hidden) return;
      if (e.key === 'Escape') closeLightbox();
      if (e.key === 'ArrowLeft') showSlide(activeIndex - 1);
      if (e.key === 'ArrowRight') showSlide(activeIndex + 1);
    });
  }

  // Scroll reveal
  function initReveal() {
    const items = document.querySelectorAll('.reveal');
    if (!items.length) return;

    const prefersReduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    if (prefersReduced || typeof window.IntersectionObserver !== 'function') {
      items.forEach(function (el) { el.classList.add('is-visible'); });
      return;
    }

    const observer = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (entry.isIntersecting) {
          entry.target.classList.add('is-visible');
          observer.unobserve(entry.target);
        }
      });
    }, { threshold: 0.12, rootMargin: '0px 0px -30px 0px' });

    items.forEach(function (el) { observer.observe(el); });
  }

  function init() {
    initTheme();
    initLanguage();
    applyReleaseToUI();
    initMobileMenu();
    initTabs();
    initLightbox();
    initReveal();
    fetchLatestRelease();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
