Geotiffy VERSION
View, edit and analyse GeoTIFF files.

Drag Geotiffy to Applications, then start it from there. To open a GeoTIFF with it, choose Open With > Geotiffy in the Finder;
projects (.geotiffy) open with it by themselves.

The commands are in the program too. To use them in Terminal, as "geotiffy --help", put a link to it on your PATH, for example:

    sudo mkdir -p /usr/local/bin
    sudo ln -s /Applications/Geotiffy.app/Contents/MacOS/geotiffy /usr/local/bin/geotiffy

To remove Geotiffy, move it from Applications to the Bin, and delete that link if you made one. What it remembers, such as the
files opened last, is in ~/Library/Application Support/geotiffy.

Manual, questions and new versions: https://github.com/WinuxNomacs/geotiffy
Licences: LICENSE-MIT.txt or LICENSE-APACHE.txt, whichever you prefer, in Geotiffy.app/Contents/Resources. THIRD-PARTY.txt there
has the notices of what is built in.
