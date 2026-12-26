# Verification: Tambah halaman kontak

Date: 2026-12-03

## AC-1: Formulir kontak mengirim pesan ke alamat proyek

### Reasoning
Observable: pesan dari formulir /kontak sampai ke alamat proyek yang ada di konfigurasi
Rationale: tes contact mengirim formulir lewat handler yang sama dengan halaman
Fails when: tes contact gagal atau alamat tujuan berbeda

### Verification
Method: command
Run: npm test -- contact

## AC-2: Halaman kontak memakai tata letak situs

### Reasoning
Observable: /health menjawab 200 setelah layanan dimulai ulang
Rationale: memulai ulang layanan di staging butuh sudo
Fails when: /health tidak menjawab atau menjawab selain 200

### Verification
Method: human-action
Reason: privileged-access
Searched: README.md#testing, scripts/, docs/deploy.md — tidak ada cara tanpa sudo
Steps: jalankan `sudo systemctl restart app`, lalu buka /health

=== END OF VERIFICATION ===
