#!/bin/sh
set -eu
export VIDEO_FORMAT=PAL
ffmpeg -v error -y -f lavfi -i 'testsrc2=s=720x576:d=6:r=25' -f lavfi -i 'sine=d=6' -target pal-dvd movie.mpg
ffmpeg -v error -y -f lavfi -i 'color=c=teal:s=720x576:d=1:r=25' -target pal-dvd blank.mpg
ffmpeg -v error -y -f lavfi -i "color=black@0:s=720x576,format=rgba,drawbox=x=50:y=100:w=250:h=50:color=yellow:t=fill:replace=1,drawbox=x=50:y=200:w=250:h=50:color=yellow:t=fill:replace=1" -frames:v 1 buttons.png
echo '<subpictures><stream><spu start="00:00:00.00" force="yes" highlight="buttons.png" select="buttons.png"><button name="a" x0="50" y0="100" x1="300" y1="150" down="b"/><button name="b" x0="50" y0="200" x1="300" y1="250" up="a"/></spu></stream></subpictures>' >buttons.xml
spumux buttons.xml <blank.mpg >menu.mpg
echo '<dvdauthor dest="disc"><vmgm/><titleset><menus><pgc entry="root"><vob file="menu.mpg" pause="inf"/><button name="a">jump title 1 chapter 1;</button><button name="b">jump title 1 chapter 2;</button></pgc></menus><titles><pgc><vob file="movie.mpg" chapters="0,3"/></pgc></titles></titleset></dvdauthor>' >disc.xml
dvdauthor -x disc.xml
if [ "$(uname)" = Darwin ]; then
  hdiutil makehybrid -udf -iso -o movie.iso disc
else
  genisoimage -dvd-video -udf -o movie.iso disc
fi
