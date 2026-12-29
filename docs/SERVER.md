# Tive on a computer without a screen

A server, a Mac mini in a cupboard, a container: the bridge runs the agents there, and you use them from the apps on your
other computers and phones, or with `tive`.

## By ssh, with one command

From a computer that has Tive already:

```bash
tive computer setup ann@server       # copies the bridge there and starts it
tive --on server list                # any command, there
```

It needs no root and opens no port: all goes through your `ssh`, with your keys and settings. In the app, choose the computer at
the foot of the list of chats. For another kind of computer than yours, `--program` names a bridge that was built for it.

## On the computer itself

Unpack `tive-server-…-linux-….tar.gz` to a folder in your `PATH`, or install the `.deb` or `.rpm`. Then:

```bash
tive service install                 # runs from now on, also after a restart
tive pair                            # shows a code for a phone, and a link for a computer
tive device list                     # who may connect; tive device remove NAME cuts one off
```

Without the service it starts when someone connects by ssh or uses `tive`, and ends half an hour after nobody needs it any more:
no app, no agent, no terminal, no schedule, and no phone that may connect.

## In a container

```bash
docker build -f packaging/docker/Dockerfile -t tive .
docker run -d --name tive -v tive:/home/tive --restart unless-stopped tive
docker exec -it tive tive pair
```

The home is a volume, so agents that you install there, their sign-ins and your chats stay.

## Files, ports and chats

```bash
tive copy dist server:~/site         # files and folders, either way
tive forward 3000 --on server        # its port 3000 is http://localhost:3000 here
tive forward 8080 --back --on server # and the other way round
tive forward ssh-agent --on server   # it can use your keys for git while this runs
tive move "Fix the login" --to server    # a chat goes on there, with its project
tive terminal new --attach --on server   # a terminal of there, here
```

## Agents

Install and sign in to them there as you would by hand: `tive terminal new --attach --on server` is a terminal to do it in.
Sign-ins that open a page and come back to `localhost` work if you click their address in the app: it leads that port here.
