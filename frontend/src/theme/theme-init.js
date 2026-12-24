// Theme init, loaded by index.html as a classic <script src="/theme-init.js"> before first paint
// (CSP script-src 'self', no inline script). GET /theme-init.js (src/controllers/theme_init.rs)
// serves this file with the flag line below rewritten from the admin switch ink_theme_enabled.
// Keep it ES2017: no import/export, no globals, never throw. src/lib/theme takes over after load.
(function () {
  var inkTheme = 'enabled'; // @server-flag
  // @generated theme-colors:start
  var THEME_COLOR = { light: '#ffffff', ink: '#111315' };
  // @generated theme-colors:end
  try {
    var root = document.documentElement;
    var isOn = (inkTheme === 'enabled');
    var resolved = 'light';
    if (isOn) {
      var stored = null;
      try {
        stored = window.localStorage.getItem('fcaj:theme');
      } catch (storageError) {
        stored = null;
      }
      if (stored === 'ink' || stored === 'light') {
        resolved = stored;
      } else {
        try {
          if (typeof window.matchMedia === 'function' && window.matchMedia('(prefers-color-scheme: dark)').matches) {
            resolved = 'ink';
          }
        } catch (mediaError) {
          resolved = 'light';
        }
      }
    }
    root.setAttribute('data-theme', resolved);
    root.setAttribute('data-ink-theme', isOn ? 'enabled' : 'disabled');
    var scheme = document.querySelector('meta[name="color-scheme"]');
    if (scheme) scheme.setAttribute('content', resolved === 'ink' ? 'dark' : 'light');
    var themeColor = document.querySelector('meta[name="theme-color"]');
    if (themeColor) themeColor.setAttribute('content', THEME_COLOR[resolved]);
  } catch (error) {
    // The page stays Light with the theme controls hidden (no data-ink-theme).
  }
})();
