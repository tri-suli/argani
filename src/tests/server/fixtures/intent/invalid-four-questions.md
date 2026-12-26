# Intent: Tambah halaman kontak

Status: draft
Risk: low
Date: 2026-12-03

## Problem
Pengunjung tidak bisa menghubungi proyek dari situs.

## Desired outcome
Pengunjung mengirim pesan dari halaman kontak.

## Affected users and systems
- pengunjung situs

## Constraints
- tanpa layanan pihak ketiga

## Acceptance criteria
1. [ ] Formulir kontak mengirim pesan ke alamat proyek
2. [ ] Halaman kontak memakai tata letak situs

## Out of scope
- nomor telepon

## Open questions
- None

## Questions for human
Question: Formulir mengirim ke alamat mana?
Context: Proyek punya dua alamat di konfigurasi. Intent tidak bisa disetujui tanpa pilihan ini.
Choice: single
1. info@contoh.test
2. halo@contoh.test

Question: Siapa penerima?
Context: Belum jelas.

Question: Teks apa yang tampil setelah pesan terkirim?
Context: Situs belum punya teks konfirmasi.

Question: Bahasa apa yang dipakai formulir?
Context: Situs memakai README.md berbahasa Inggris. Halaman lain berbahasa Indonesia! Mana yang benar?

=== END OF INTENT ===
