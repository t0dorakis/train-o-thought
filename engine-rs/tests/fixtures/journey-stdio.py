#!/usr/bin/env python3
"""Stand in for the words child during the editor journey."""
import json
import re
import sys

print('{"ready":true}', flush=True)
for line in sys.stdin:
    body = json.loads(line)
    if body['op'] == 'candidates':
        reply = {'candidates': [['strolling', -0.2], ['moving', -0.8], ['going', -1.2]]}
    else:
        assert body['op'] == 'score'
        text = body['text'].encode()
        reply = {'tokens': [[m.start(), m.end(), -2] for m in re.finditer(rb'\w+', text)]}
    print(json.dumps(reply), flush=True)
