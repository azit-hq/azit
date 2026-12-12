import httpx

from azit_bot.api import AzitClient, ItemInfo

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
