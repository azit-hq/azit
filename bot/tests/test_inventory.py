import httpx

from azit_bot.api import AzitClient, InventoryEntry, ItemInfo
from azit_bot.inventory import format_inventory

KEY = "k" * 32
USER = 123456789012345678


def item(name: str) -> ItemInfo:
    return ItemInfo(id=1, key="item", name=name, description="", max_stack=None, is_active=True)


async def test_inventory_parses_entries() -> None:
    seen: list[httpx.Request] = []

    def handler(request: httpx.Request) -> httpx.Response:
        seen.append(request)
        body = {
            "entries": [
                {
                    "item": {
                        "id": 1,
                        "key": "fishing_rod",
                        "name": "낚싯대",
                        "description": "",
                        "max_stack": 1,
                        "is_active": True,
                    },
                    "quantity": 1,
                }
            ]
        }
        return httpx.Response(200, json=body)

    api = AzitClient("http://api", KEY, transport=httpx.MockTransport(handler))
    inventory = await api.inventory(USER)

    assert seen[0].url.path == "/v1/me/inventory"
    assert seen[0].headers["X-Azit-Act-As"] == str(USER)
    assert inventory.entries[0].item.max_stack == 1


def test_format_inventory_lists_items() -> None:
    entries = [
        InventoryEntry(item=item("낚싯대"), quantity=1),
        InventoryEntry(item=item("미끼"), quantity=1200),
    ]
    assert format_inventory(entries) == "- 낚싯대 1개\n- 미끼 1,200개"


def test_format_inventory_when_empty() -> None:
    assert format_inventory([]) == "가진 아이템이 없습니다."
