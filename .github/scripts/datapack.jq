def published_pack($game):
  [.packs[] | select(.game == $game)] | max_by(.format_version);

def league($game):
  split(".") | map(tonumber) | if $game == "poe2" then .[:3] else .[:2] end;

def first_release($game; $patch):
  ($patch | league($game)) as $league
  | [.assets[]
     | (.name | capture("^datapack-(?<game>poe[12])-f[0-9]+-(?<patch>[0-9]+(\\.[0-9]+)+)-")) as $asset
     | select($asset.game == $game and ($asset.patch | league($game)) == $league)
     | .created_at] | min // empty;
