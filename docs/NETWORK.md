# Every address Tive talks to

Nothing about what you do is counted or sent anywhere: there is no telemetry. This is all there is, why, and how to turn it off.
The agents you use talk to their own services; that is between you and them, and not in this list.

| Address | When | What is sent | Off |
|---|---|---|---|
| `tive.310898.xyz` (relay) | Once a phone or another computer is paired | Encrypted traffic between your devices when they find no direct way. The relay sees addresses and amounts, never what is in it | Pair nothing, or name your own in `TIVE_RELAYS` |
| Relays and address lookup of [iroh](https://iroh.computer) (`*.iroh.link`) | The same | The same, and the public key of this bridge with where it can be reached | `TIVE_RELAYS="only https://…"` leaves out these relays |
| `tive.310898.xyz` (push) | An agent is done or needs you, and a phone with notifications is paired | A message sealed with a key that only your phone has. Google passes it on (`fcm.googleapis.com`) | Turn off notifications on the phone, or name your own in `TIVE_PUSH_URL` |
| Another computer, through your own `ssh` | You add one by its address, or name it in a `tive` command | What `ssh` sends, as you, and in it all that goes between the two | Remove it from the list of computers |
| `cdn.agentclientprotocol.com` | You open “Add an agent” | A request for the public list of agents | Do not open it |
| The websites of agents (`code.claude.com`, `developers.openai.com`, `opencode.ai`, `pi.dev`) | You click “How to get it” on the first page | They open in your browser | Do not click it |
| `huggingface.co` | You choose a dictation model that runs on your computer | A request for the file | Choose another, or `TIVE_MODELS_URL` |
| `generativelanguage.googleapis.com`, `openrouter.ai` | You dictate, after you chose such a model and gave your key | What you said, as sound | Choose a model that runs on your computer |
| GitHub, through your own `gh` | You look at a pull request or at issues, or watch one | What `gh` asks for, as you | Do not use them |
| `avatars.githubusercontent.com` | You look at the history of a project that is on GitHub, with `gh` signed in | A request for the small public picture of each person in it, once a month | Sign out of `gh`, or do not open the history |
| The one server a secret is for, such as `api.stripe.com` | You typed a key on the card an agent asked for, and allowed the chat to use it | The request of the agent, with your key in one header | Say no on the card, or `tive secret forget` |
| Where the app was built to look for a newer version | A few times a day while the app is open, or on `tive update`; only in builds that were given an address | A request for the list of versions, and for the newer one | Settings, About, New versions: Never |

Between your devices everything is encrypted from end to end, whichever way it takes. A browser in Tive is a browser: pages
load what they load. `localhost` addresses are not listed; they never leave your computer.

Whoever adds an address to the code adds it here: `tests/network.rs` in the bridge fails otherwise.
