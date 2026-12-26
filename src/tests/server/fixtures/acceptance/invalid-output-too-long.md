# Acceptance: Tambah halaman kontak

Round: 1

## AC-1
Claim: Formulir kontak mengirim pesan ke alamat proyek
Result: PASS
Exit code: 0
Evidence: output
~~~text
baris 1
baris 2
baris 3
baris 4
baris 5
baris 6
baris 7
baris 8
baris 9
baris 10
baris 11
baris 12
baris 13
baris 14
baris 15
baris 16
baris 17
baris 18
baris 19
baris 20
baris 21
baris 22
baris 23
baris 24
baris 25
baris 26
baris 27
baris 28
baris 29
baris 30
baris 31
baris 32
baris 33
baris 34
baris 35
baris 36
baris 37
baris 38
baris 39
baris 40
baris 41
baris 42
baris 43
baris 44
baris 45
baris 46
baris 47
baris 48
baris 49
baris 50
baris 51
baris 52
baris 53
baris 54
baris 55
baris 56
baris 57
baris 58
baris 59
baris 60
baris 61
baris 62
baris 63
baris 64
baris 65
baris 66
baris 67
baris 68
baris 69
baris 70
baris 71
baris 72
baris 73
baris 74
baris 75
baris 76
baris 77
baris 78
baris 79
baris 80
baris 81
baris 82
baris 83
baris 84
baris 85
baris 86
baris 87
baris 88
baris 89
baris 90
baris 91
baris 92
baris 93
baris 94
baris 95
baris 96
baris 97
baris 98
baris 99
baris 100
baris 101
baris 102
baris 103
baris 104
baris 105
baris 106
baris 107
baris 108
baris 109
baris 110
baris 111
baris 112
baris 113
baris 114
baris 115
baris 116
baris 117
baris 118
baris 119
baris 120
baris 121
baris 122
baris 123
baris 124
baris 125
baris 126
baris 127
baris 128
baris 129
baris 130
baris 131
baris 132
baris 133
baris 134
baris 135
baris 136
baris 137
baris 138
baris 139
baris 140
baris 141
baris 142
baris 143
baris 144
baris 145
baris 146
baris 147
baris 148
baris 149
baris 150
baris 151
baris 152
baris 153
baris 154
baris 155
baris 156
baris 157
baris 158
baris 159
baris 160
baris 161
baris 162
baris 163
baris 164
baris 165
baris 166
baris 167
baris 168
baris 169
baris 170
baris 171
baris 172
baris 173
baris 174
baris 175
baris 176
baris 177
baris 178
baris 179
baris 180
baris 181
baris 182
baris 183
baris 184
baris 185
baris 186
baris 187
baris 188
baris 189
baris 190
baris 191
baris 192
baris 193
baris 194
baris 195
baris 196
baris 197
baris 198
baris 199
baris 200
baris 201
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
