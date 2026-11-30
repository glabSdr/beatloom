Beatloom {{VERSION}} -- TEST BUILD ({{PLATFORM}})
====================================================

This is a local test build for manual checking, not a release. It has no
installer, no Developer ID / Authenticode signature and it does not update
itself. Delete the folder to remove it (settings stay in the config folder
listed below).

RUN IT
------
Windows (x64 or ARM64):
          unzip the whole archive into a folder (paths with spaces are fine),
          then double-click beatloom.exe. The ARM64 zip is a native ARM64 exe
          for Windows on ARM (Snapdragon / Surface Pro X); the x64 zip also runs
          there, emulated.
Linux (x86-64 or ARM64):
          tar xzf beatloom-*.tar.gz
          cd beatloom-*-linux-* && ./beatloom
          Needs WebKitGTK 4.1, GTK 3, libsoup 3, ALSA and libxdo. libxdo is often
          missing: Debian/Ubuntu "sudo apt install libxdo3", Fedora "sudo dnf
          install libxdo". Check with: ldd ./beatloom | grep "not found"
          Needs glibc 2.39 or newer: Ubuntu 24.04+, Debian 13 (trixie)+,
          Fedora 40+, Raspberry Pi OS based on trixie. It will NOT start on
          Debian 12 / Raspberry Pi OS bookworm or Ubuntu 22.04 ("GLIBC_2.39 not
          found"). Check with: ldd --version
macOS (one universal app for Intel and Apple Silicon, macOS 11 or newer):
          double-click the .tar.gz (Archive Utility) or: tar xzf beatloom-*.tar.gz
          Move Beatloom.app anywhere (e.g. Applications) and double-click it.
          From Terminal, with stderr visible:
            ./beatloom-*-macos-universal/Beatloom.app/Contents/MacOS/beatloom

UNSIGNED-BINARY WARNINGS (expected)
-----------------------------------
Windows SmartScreen: "Windows protected your PC" -> click "More info" -> "Run anyway".
Antivirus may quarantine an unsigned exe (more likely for the ARM64 one, which
few people run). Do not fight it: note the product name and the message in the
checklist, restore the file or test on another machine.
Linux: if it will not start, check it is executable: chmod +x beatloom
macOS: the app is AD-HOC signed (Apple Silicon refuses to run unsigned arm64
code at all). That is not an Apple Developer ID signature, so a QUARANTINED copy
gets "cannot be opened because Apple cannot check it" / "Beatloom is damaged":
  - macOS 14 and older: right-click Beatloom.app -> Open -> Open.
  - macOS 15 and newer: try to open it once, then System Settings -> Privacy &
    Security -> scroll down -> "Open Anyway".
  - Or in Terminal:  xattr -dr com.apple.quarantine Beatloom.app
Files copied from a USB stick or with scp are usually NOT quarantined; files
downloaded with a browser, AirDrop or mail are. Check with:
  xattr -l Beatloom.app     (com.apple.quarantine listed = quarantined)
Check the signature with:  codesign -dv Beatloom.app   (expect "Signature=adhoc")
The first launch asks for microphone access only when you record (step 6).

WEBVIEW2 (Windows only)
-----------------------
The UI runs in Microsoft Edge WebView2, preinstalled on Windows 10 and 11
(x64 and ARM64). If the window never appears or you get a WebView2 error,
install the "Microsoft Edge WebView2 Runtime" (Evergreen) from Microsoft's
site, then retry.

WHERE THINGS LIVE
-----------------
Settings and user synth presets:
  Windows: %APPDATA%\beatloom\     (settings.json, presets\)
  Linux:   ~/.config/beatloom/     (or $XDG_CONFIG_HOME/beatloom)
  macOS:   ~/Library/Application Support/beatloom/
Projects:  wherever you save them; the default folder is Documents/Beatloom
           (Linux: ~/Documents/Beatloom, or ~/Beatloom without Documents).
           Recordings go into <project folder>/assets/.
Logs:      there is no log file. Messages go to stderr (see below).

NO AUDIO DEVICE?
----------------
The app still starts. The status bar (bottom) shows "no audio device", and
export to WAV still works.

REPORTING A CRASH OR A BUG
--------------------------
1. Write down the exact steps, starting from launch.
2. Run it again with stderr captured:
     Windows (PowerShell, in the folder):
       Start-Process .\beatloom.exe -RedirectStandardError stderr.txt -Wait
     Linux:
       ./beatloom 2> stderr.txt
     macOS (Terminal, next to Beatloom.app):
       ./Beatloom.app/Contents/MacOS/beatloom 2> stderr.txt
     macOS crash reports: Console app -> Crash Reports -> beatloom (or
     ~/Library/Logs/DiagnosticReports/beatloom-*.ips): attach the file.
3. Send the steps, stderr.txt, the build name ({{VERSION}}), the OS version,
   the machine (Intel or Apple Silicon Mac, ARM or x64 PC) and, if it is about
   a project, the project file.
Use TEST-CHECKLIST.md (next to the archives) to record results.
