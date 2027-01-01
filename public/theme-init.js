(function () {
  var bgMap = { light: '#F7F3E8', galaxy: '#0A1628', paper: '#F7F3E8', dark: '#1E1E1E' };
  var theme = 'paper';
  try {
    var raw = localStorage.getItem('leekwriter-theme');
    if (raw) {
      var state = JSON.parse(raw).state || {};
      var candidate = state.resolvedTheme || state.theme;
      if (candidate === 'night') candidate = 'dark';
      if (Object.prototype.hasOwnProperty.call(bgMap, candidate)) {
        theme = candidate;
      }
    }
  } catch (e) {
    // ignore storage errors before hydration
  }

  var bg = bgMap[theme] || bgMap.paper;
  document.documentElement.classList.remove('light', 'dark', 'galaxy', 'paper');
  document.documentElement.classList.add(theme);
  document.body.style.backgroundColor = bg;
  document.documentElement.style.setProperty('--loader-bg', bg);
})();
