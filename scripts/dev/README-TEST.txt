Beatloom {{VERSION}} -- TEST BUILD ({{PLATFORM}})
====================================================

This is a local test build for manual checking, not a release. It is unsigned,
it has no installer and it does not update itself. Delete the folder to remove it
(settings stay in the config folder listed below).

RUN IT
------
Windows:  unzip the whole archive into a folder (paths with spaces are fine),
          then double-click beatloom.exe.
Linux:    tar xzf beatloom-*.tar.gz
          cd beatloom-*-linux-x86_64 && ./beatloom
          Needs WebKitGTK 4.1, GTK 3, libsoup 3, ALSA and libxdo. libxdo is often
          missing: Debian/Ubuntu "sudo apt install libxdo3", Fedora "sudo dnf
          install libxdo". Check with: ldd ./beatloom | grep "not found"

UNSIGNED-BINARY WARNINGS (expected)
-----------------------------------
Windows SmartScreen: "Windows protected your PC" -> click "More info" -> "Run anyway".
Antivirus may quarantine an unsigned exe. Do not fight it: note the product name
and the message in the checklist, restore the file or test on another machine.
Linux: if it will not start, check it is executable: chmod +x beatloom

WEBVIEW2 (Windows only)
-----------------------
The UI runs in Microsoft Edge WebView2, preinstalled on Windows 10 and 11.
If the window never appears or you get a WebView2 error, install the
"Microsoft Edge WebView2 Runtime" (Evergreen) from Microsoft's site, then retry.

WHERE THINGS LIVE
-----------------
Settings and user synth presets:
  Windows: %APPDATA%\beatloom\     (settings.json, presets\)
  Linux:   ~/.config/beatloom/     (or $XDG_CONFIG_HOME/beatloom)
Projects:  wherever you save them; the default folder is Documents\Beatloom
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
3. Send the steps, stderr.txt, the build name ({{VERSION}}), the OS version
   and, if it is about a project, the project file.
Use TEST-CHECKLIST.md (next to the archives) to record results.
