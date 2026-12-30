Bundled Tesseract OCR goes here at build time on BrunoPC.

Install-Tauri-Prototype.cmd copies, from the official UB-Mannheim
Tesseract install (C:\Program Files\Tesseract-OCR), into this folder:
  tesseract.exe, its *.dll files, and tessdata\eng.traineddata

tauri.conf.json maps this folder to "tesseract" in the app bundle, so
the NSIS installer lays it down beside the app exe and shadow.rs finds
it first (no separate Tesseract install for friends). This README is
only a placeholder so the folder exists in the source package; if the
copy step was skipped, the build still succeeds but pickup-line OCR
falls back to a system Tesseract install.
