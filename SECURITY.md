# Security

## If you find a hole

Please tell us before you tell others: on GitHub, under **Security**, **Report a vulnerability**. Say what one can do with it
and how to try it. You get an answer within a week. There is no money for it, but thanks by name if you like.

Please do not try things out on computers, relays or accounts of other people.

## What Tive holds against, and what not

- **Who can connect.** The bridge listens on `127.0.0.1` only, and asks everyone for a token. Websites are refused. Phones and other
  computers get in by a code that works once, for five minutes, and then by a key of their own. One that is removed is cut off at once, and one can be let in
  only to look, or only to chat.
- **In between.** Everything between your devices is encrypted from end to end, whichever way it takes; relays see addresses and
  amounts. The keys are agreed on in two ways at once, one of which is meant to hold against quantum computers (X25519 and
  ML-KEM-768). A device from before that was built in still connects, with the first way alone. By `ssh`, it is what your `ssh` does.
- **Projects of strangers** run nothing before you say that you trust their folder.
- **Agents** are held to the access you choose, and are asked about before they type in your terminals, use your browser, or go to another
  computer. This stops mistakes, and pages that talk an agent into something. It is **not a sandbox**: an agent that may run
  commands is a program of yours, and one that means harm can get around it. Use a container or another user for that.
- **Whoever has your phone, unlocked, has your computer**: it can open a terminal. There is a lock for the app, in its settings.
- **Other programs of yours on the same computer** can read the token, as they can read all your files.

`docs/NETWORK.md` lists every address that Tive talks to. `docs/ARCHITECTURE.md` says how all of this is built.
