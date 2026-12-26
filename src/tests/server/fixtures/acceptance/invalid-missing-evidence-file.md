# Acceptance: Tambah halaman kontak

Round: 1

## AC-1
Claim: Formulir kontak mengirim pesan ke alamat proyek
Result: PASS
Exit code: 0
Evidence: output
~~~text
2 passed
~~~

Evidence: log evidence/ac-1-output.log

## AC-2
Claim: Halaman kontak memakai tata letak situs
Result: PASS
Explanation: Kepala dan kaki halaman sama dengan halaman lain di situs.
Evidence: quote src/pages/contact.html:1-3
~~~text
<header>
<main>
<footer>
~~~
Evidence: screenshot evidence/ac-2-halaman-kontak.png — halaman /kontak dengan kepala dan kaki situs

## Request deviations
- Permintaan menyebut nomor telepon; halaman hanya memuat formulir.

=== END OF ACCEPTANCE ===
