"""Content names match the JavaScript client (issue #28).

The expected texts and names were produced by ``JSON.stringify`` and
``contentName`` in js/src/services/link-db-service.js; js/tests/references.test.js
checks the same vectors.
"""

import math

import pytest

from links_client.js_json import stringify
from links_client.services.link_db_service import content_name

VECTORS = [
    ({"label": "Home", "to": "/"}, '{"label":"Home","to":"/"}', "menu-item-d6f506b022f3"),
    ({"label": "x", "1": "y"}, '{"1":"y","label":"x"}', "menu-item-aa1e96a3e9e6"),
    ({"label": "x", "order": 1.0}, '{"label":"x","order":1}', "menu-item-c5fc2d52db8f"),
    (
        {"10": 1, "2": 2, "02": 3, "a": 4, "4294967295": 5, "4294967294": 6},
        '{"2":2,"10":1,"4294967294":6,"02":3,"a":4,"4294967295":5}',
        "menu-item-6581b089ae24",
    ),
    (
        {"n": 1e-7, "m": 1e21, "k": 123.456, "z": -0.0, "big": 2**60, "small": 5e-324, "half": 0.5, "e20": 1e20},
        '{"n":1e-7,"m":1e+21,"k":123.456,"z":0,"big":1152921504606847000,"small":5e-324,'
        '"half":0.5,"e20":100000000000000000000}',
        "menu-item-2dce9cd1de18",
    ),
    (
        {"s": "it's \"q\" \n\t\u0001\u007f Главное 😀 \\"},
        '{"s":"it\'s \\"q\\" \\n\\t\\u0001\u007f Главное 😀 \\\\"}',
        "menu-item-78b59864a873",
    ),
    (
        {"label": "Group", "items": [], "nested": {"b": [1, 2.5, None, True, False], "a": {}}},
        '{"label":"Group","items":[],"nested":{"b":[1,2.5,null,true,false],"a":{}}}',
        "menu-item-c322a5b906cc",
    ),
]


@pytest.mark.parametrize("value, text, name", VECTORS)
def test_serializes_and_names_content_like_the_javascript_client(value, text, name):
    assert stringify(value) == text
    assert content_name("menu-item", value) == name


def test_writes_numbers_like_javascript():
    assert stringify([1.0, -0.0, 1e-7, 1e-6, 0.000001234, 1.5e300, -2.5, 10**21, 2**53]) == (
        "[1,0,1e-7,0.000001,0.000001234,1.5e+300,-2.5,1e+21,9007199254740992]"
    )
    assert stringify([math.nan, math.inf, -math.inf]) == "[null,null,null]"


def test_escapes_lone_surrogates_like_javascript():
    assert stringify("\ud800") == '"\\ud800"'


def test_refuses_circular_and_unknown_values():
    looped = {"label": "loop"}
    looped["self"] = looped
    with pytest.raises(ValueError, match="Circular reference"):
        stringify(looped)
    with pytest.raises(TypeError, match="not JSON serializable"):
        stringify({"x": object()})
