#!/bin/sh
# The agent in a container. The first start needs SIPHON_SERVER, SIPHON_CODE and, if the command
# from SIPHON has one, SIPHON_PIN. Later starts go on with what is in /var/lib/siphon-agent.
set -eu
case "$(siphon-agent status 2>&1)" in
  *'not set up'*)
    need='is missing. The command that SIPHON shows for a new agent has it.'
    siphon-agent enroll "${SIPHON_SERVER:?$need}" "${SIPHON_CODE:?$need}" ${SIPHON_PIN:+--pin "$SIPHON_PIN"}
    ;;
esac
exec siphon-agent run
