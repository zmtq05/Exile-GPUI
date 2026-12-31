"""앱 글꼴의 이름만 맑은 고딕으로 바꾼다. 한글·영어 두 이름으로 글꼴을 찾는 테스트가 쓴다."""

import sys

from fontTools.ttLib import TTFont

FAMILIES = {0x409: "Malgun Gothic", 0x412: "맑은 고딕"}

source, output = sys.argv[1:]
font = TTFont(source)
names = font["name"]
names.names = []
for language, family in FAMILIES.items():
    for name_id, text in {1: family, 2: "Regular", 3: "exile-gpui test font", 4: family, 6: "MalgunGothic"}.items():
        names.setName(text, name_id, 3, 1, language)
font.save(output)
