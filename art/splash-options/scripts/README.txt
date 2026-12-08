Draft generators for the splash options (pixel art, 320x240 scaled 2x).
Run with Python 3 + Pillow, output directory as the argument, e.g.
  python3 splash_opts.py ../            (F*, S*, G1-G4, A*)
  python3 splash_g2.py ../              (G5-G8; also prunes the folder!)
  python3 splash_real.py ../            (R*: noise-shaded mountains)
  python3 splash_detail.py ../          (D*: detailed two-summit mountain)
The others load splash_opts.py from this folder.
Chosen: G6 -> firmware/make-images.py
        S4 -> tools/make-splash.py (-> rootfs/splash.png: the system splash, messages under it)
        S5 -> tools/make-splash.py (-> rootfs/rgui/aarkos-wallpaper.png, darkened)
