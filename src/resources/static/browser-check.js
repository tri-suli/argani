// Copied to the build without a transform, so this file must stay ES5.
(function () {
  var supported = 'noModule' in document.createElement('script') &&
    typeof CSS !== 'undefined' &&
    typeof CSS.registerProperty === 'function' &&
    CSS.supports('color', 'color-mix(in srgb, red, blue)');
  if (supported) {
    return;
  }
  var chosen = null;
  try {
    chosen = window.localStorage.getItem('argani-language');
  } catch (blocked) {
    // Storage is blocked; the browser language applies.
  }
  var language = (chosen || navigator.language || '').toLowerCase().split('-')[0] === 'id' ? 'id' : 'en';
  document.getElementById('browser-too-old-' + language).removeAttribute('hidden');
  document.getElementById('office-loading').setAttribute('hidden', '');
  window.arganiBrowserTooOld = true;
}());
