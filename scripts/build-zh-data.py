"""Builds the Chinese reading tables Kokoro's Chinese phonemiser embeds, from two MIT-licensed
data files (nothing from either package is executed):

  - pypinyin's pinyin_dict.json and phrases_dict.json  (https://github.com/mozillazg/python-pinyin)
  - jieba's dict.txt, the word frequencies             (https://github.com/fxsjy/jieba)

Usage:  python scripts/build-zh-data.py <pypinyin-folder> <jieba-dict.txt>
Writes rust/scanmaster-core/data/kokoro/zh/{chars,phrases,words}.tsv
"""
import json
import os
import re
import sys

TONES = {
    'ā': ('a', 1), 'á': ('a', 2), 'ǎ': ('a', 3), 'à': ('a', 4),
    'ē': ('e', 1), 'é': ('e', 2), 'ě': ('e', 3), 'è': ('e', 4),
    'ī': ('i', 1), 'í': ('i', 2), 'ǐ': ('i', 3), 'ì': ('i', 4),
    'ō': ('o', 1), 'ó': ('o', 2), 'ǒ': ('o', 3), 'ò': ('o', 4),
    'ū': ('u', 1), 'ú': ('u', 2), 'ǔ': ('u', 3), 'ù': ('u', 4),
    'ǖ': ('v', 1), 'ǘ': ('v', 2), 'ǚ': ('v', 3), 'ǜ': ('v', 4),
    'ń': ('n', 2), 'ň': ('n', 3), 'ǹ': ('n', 4),
    'ḿ': ('m', 2),
    'ế': ('ê', 2), 'ề': ('ê', 4),
}


def tone3(pinyin):
    """'nǐ' -> 'ni3', 'lǜ' -> 'lv4', 'de' -> 'de5' (pypinyin's TONE3 with the neutral tone as 5)."""
    out, tone = [], 5
    for c in pinyin:
        if c in TONES:
            c, tone = TONES[c][0], TONES[c][1]
        elif c == 'ü':
            c = 'v'
        out.append(c)
    return ''.join(out) + str(tone)


def main(pypinyin_dir, jieba_dict, out_dir):
    os.makedirs(out_dir, exist_ok=True)
    chars = json.load(open(os.path.join(pypinyin_dir, 'pinyin_dict.json'), encoding='utf-8'))
    with open(os.path.join(out_dir, 'chars.tsv'), 'w', encoding='utf-8', newline='\n') as f:
        for code in sorted(chars, key=int):
            first = chars[code].split(',')[0]
            f.write(f'{int(code):X}\t{tone3(first)}\n')
    phrases = json.load(open(os.path.join(pypinyin_dir, 'phrases_dict.json'), encoding='utf-8'))
    count = 0
    with open(os.path.join(out_dir, 'phrases.tsv'), 'w', encoding='utf-8', newline='\n') as f:
        for phrase in sorted(phrases):
            syllables = [tone3(options[0]) for options in phrases[phrase]]
            if len(syllables) != len(phrase):
                continue
            f.write(f'{phrase}\t{" ".join(syllables)}\n')
            count += 1
    words = 0
    with open(os.path.join(out_dir, 'words.tsv'), 'w', encoding='utf-8', newline='\n') as f:
        for line in open(jieba_dict, encoding='utf-8'):
            parts = line.split()
            if len(parts) < 2 or not re.fullmatch(r'[一-鿿]{2,}', parts[0]):
                continue
            freq = int(parts[1])
            if freq < 3:
                continue
            f.write(f'{parts[0]}\t{freq}\n')
            words += 1
    print(len(chars), 'characters,', count, 'phrases,', words, 'words')


if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2], os.path.join(os.path.dirname(__file__), '..', 'rust', 'scanmaster-core', 'data', 'kokoro', 'zh'))
