function startOffice(): void {
  if (window.arganiBrowserTooOld) {
    return;
  }

  // There is no message catalog to load yet.
  document.getElementById('office-loading')?.setAttribute('hidden', '');
}

export default startOffice;
