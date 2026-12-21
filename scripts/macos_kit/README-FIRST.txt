OpenBF - Star Wars Battlefront II on your Mac
=============================================

You need:

- A Mac with Apple Silicon (an M1 chip or newer). To check, open the Apple
  menu, then About This Mac: it should say "Chip: Apple M...". Macs with an
  Intel processor are not supported.
- macOS 11 (Big Sur) or newer.
- Star Wars Battlefront II (Classic, 2005) in your Steam library.
  (Not the newer "Classic Collection": that one does not work.)
- About 30 GB free on the Mac.

This folder does not contain the game. The first time, it builds the game
from your own copy. That takes between 15 minutes and an hour, once.


UNLOCK (once for each new download)
-----------------------------------

macOS blocks programs downloaded from the internet until Apple has checked
them. OpenBF is a small fan project, so Apple has not. This step tells
macOS that you trust this one folder.

1. Move this OpenBF folder into your home folder: in Finder, choose Go,
   then Home, and drag OpenBF there. (Not into Documents, Desktop or
   Downloads: macOS guards those, and would ask OpenBF's permission.)

2. Open Terminal: press Command and Space together, type Terminal, and
   press Return.

3. Type this into Terminal, ending with a space. Do not press Return yet:

       xattr -dr com.apple.quarantine

4. Drag the OpenBF folder from Finder onto the Terminal window. Its
   location appears after what you typed. Now press Return. Nothing is
   printed: that means it worked. Leave Terminal open for the next part.

Keep OpenBF.app inside the OpenBF folder. Do not move it to Applications.

If you open OpenBF.app before doing this, macOS says it cannot be opened
or that Apple could not verify it. Click Done and do the steps above. (The
"Open Anyway" button in System Settings is not enough for OpenBF.)


GETTING THE GAME'S FILES (once)
-------------------------------

Steam for Mac does not offer to install Battlefront II, because it is a
Windows game. It will still download the game's files for you:

1. Install Steam from https://store.steampowered.com/about/ if you do not
   have it, open it, and sign in with the account that owns Battlefront II.

2. In Terminal, type this and press Return:

       open steam://open/console

   Steam shows its Console page.

3. Click the box at the bottom of the Console, type this and press Return:

       download_depot 6060 6061

4. Steam now downloads about 6 GB, without showing any progress. Leave
   Steam open until the Console says "Depot download complete". That can
   take a while.

Keep these files: OpenBF reads them again for every update.

If the Console says "missing app info", Battlefront II is not in this
Steam account's library.


BUILDING THE GAME (once)
------------------------

1. Double-click OpenBF.app.

2. It should say "Found Battlefront II in Steam".

   If it does not: if the download had not finished, quit OpenBF and open
   it again. Otherwise click the Battlefront II box. In the window that
   opens, press Command, Shift and G together, paste this line, press
   Return, then click Open:

       ~/Library/Application Support/Steam/Steam.AppBundle/Steam/Contents/MacOS/steamapps/content/app_6060/depot_6061

3. Click "Build game". Leave the Mac on and plugged in. You can use the Mac
   meanwhile.

4. When it says "Ready to play", click Play.

(Own the game on GOG or on a Windows PC instead? Copy its folder, the one
with GameData inside, to the Mac and choose that folder in step 2.)


PLAYING TOGETHER
----------------

1. Install Tailscale from the Mac App Store or from
   https://tailscale.com/download and sign in (an Apple, Google or
   Microsoft account is fine). Allow it to add a VPN configuration when
   macOS asks.

2. Open the invite link you were sent, and accept it.

3. In the game: Multiplayer, then Join Game. Type the address you were sent
   (it starts with 100.) and join.

4. If macOS asks whether openbf may accept incoming network connections, or
   find devices on your local network, click Allow.


UPDATES
-------

Each time you open OpenBF.app, it looks for a new version. When there is
one, it says "A new version of OpenBF is out" beside an Update button.
Click Update: it downloads the new version, puts it in place, starts again
and updates your game. That takes a few seconds, or about an hour when the
game's data changed too. These updates need no Terminal step. Your player
profile and saves are kept.

Everyone needs the same version, or the game will not connect. When it
cannot, the game says whose version is the older one.

Without the button (a copy from before it, or the update failed), with the
new zip:

1. Quit OpenBF. Unzip the new zip: it makes a new OpenBF folder (Finder may
   call it "OpenBF 2").

2. Drag OpenBF.app from the new folder into your old OpenBF folder, and
   choose Replace.

3. Open the openbf_data folder in both. Drag the "tools" folder from the
   new one into your old openbf_data folder, and choose Replace.

4. Delete the new folder. Do the UNLOCK steps again for your old OpenBF
   folder.

5. Open OpenBF.app and click "Update game". Your player profile and saves
   are kept.


IF SOMETHING GOES WRONG
-----------------------

Send the files in the "openbf_data/logs" folder to the person who sent you
this.
