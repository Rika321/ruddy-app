#!/bin/sh
# Stands in for `codex app-server` in the tests. It says what Codex 0.171.0
# says, in the same order, with no model behind it. What a turn does is chosen
# by a word in the prompt:
#
#   "browser"   opens a page in the browser Ruddy gave the thread, clicks on it and takes
#               two screenshots, one of them under a file name. It asks before the page and
#               before the click, unless the thread's settings say the browser need not ask
#   "approval"  asks before a command, and goes on by the answer
#   "wait"      starts a command and waits: a follow-up ends the turn with a
#               reply to it, Stop ends it as stopped
#   "fall"      prints a complaint and dies in the middle of the turn
#   otherwise   replies "pineapple"
#
# A turn that is told to plan reads a file and ends on a plan, whatever the prompt. As with
# Codex, the thread then stays in plan mode, in a later process too, and every turn in it ends
# on a plan, until a turn says plan mode is over. Only then does a prompt with "the plan" in
# it make the folder the plan was about, and say which sandbox the thread was opened with.
# In a thread opened to ask before anything but a plain read, it asks before making it.
#
# Ruddy writes "id" first in each request, so the id can be cut from the front.

say() { printf '%s\n' "$1"; }
id_of() { printf '%s' "$1" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p'; }
field() { printf '%s' "$2" | sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p"; }

thread="stand-in-thread"
turns=0
# A 64 by 64 red square, as a browser hands a screenshot back.
picture="iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAeUlEQVR4nO3PQQkAMAzAwEqqfyWTMxF7HINABFzm7H7dcEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY0oAUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY0oAUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFj11DCoEeQfDvOQAAAABJRU5ErkJggg=="

# What the thread's settings say about the browser Ruddy gave it: where it saves its
# files, and whether its steps ask first. And the sandbox and the asking the thread is opened with.
browser_of() {
  out=$(printf '%s' "$1" | sed -n 's/.*"--output-dir","\([^"]*\)".*/\1/p')
  case "$1" in *'"default_tools_approval_mode":"approve"'*) asks= ;; *) asks=yes ;; esac
  sandbox=$(field sandbox "$1")
  policy=$(field approvalPolicy "$1")
}
# A step of the browser: mcp <started|completed> <id> <tool> <status> <arguments> <result> <error>
# Codex never gives two items one id, so the id has this process in it: a thread that is
# carried on is talking to a new one.
mcp() { item "$1" "{\"type\":\"mcpToolCall\",\"id\":\"$2-$$-$turns\",\"server\":\"ruddy-browser\",\"tool\":\"$3\",\"status\":\"$4\",\"arguments\":$5,\"result\":$6,\"error\":$7}"; }
said() { printf '{"content":[{"type":"text","text":"%s"}],"structuredContent":null,"_meta":null}' "$1"; }
# Asks before a step of the browser, as Codex does: leave <request id> <tool> <arguments>.
# Fails if the answer is no.
leave() {
  [ -z "$asks" ] && return 0
  say "{\"id\":$1,\"method\":\"mcpServer/elicitation/request\",\"params\":{\"threadId\":\"$thread\",\"turnId\":\"turn-$turns\",\"serverName\":\"ruddy-browser\",\"environmentId\":null,\"mode\":\"form\",\"_meta\":{\"codex_approval_kind\":\"mcp_tool_call\",\"tool_name\":\"$2\",\"tool_params\":$3},\"message\":\"Allow the ruddy-browser MCP server to run tool \\\"$2\\\"?\",\"requestedSchema\":{\"type\":\"object\",\"properties\":{}}}}"
  IFS= read -r answer || exit 0
  say "{\"method\":\"serverRequest/resolved\",\"params\":{\"threadId\":\"$thread\",\"requestId\":$1}}"
  case "$answer" in *'"action":"accept"'*) return 0 ;; esac
  return 1
}
refused='{"message":"user rejected MCP tool call"}'

item() { say "{\"method\":\"item/$1\",\"params\":{\"threadId\":\"$thread\",\"turnId\":\"turn-$turns\",\"item\":$2}}"; }
# Whether the thread is in plan mode is kept beside this script: a thread outlives its process.
planning() { [ -f "$0.plans-$thread" ]; }
# How a thread that is carried on says it was left.
left() {
  if planning; then mode=plan; else mode=default; fi
  printf ',"collaborationMode":{"mode":"%s","settings":{"model":"stand-in-model","reasoning_effort":"medium","developer_instructions":null}}' "$mode"
}
reply() { item completed "{\"type\":\"agentMessage\",\"id\":\"msg-$turns-$2\",\"text\":\"$1\",\"phase\":\"final_answer\"}"; }
turn_ends() { say "{\"method\":\"turn/completed\",\"params\":{\"threadId\":\"$thread\",\"turn\":{\"id\":\"turn-$turns\",\"items\":[],\"status\":\"$1\",\"error\":$2}}}"; }
command() { printf '{"type":"commandExecution","id":"exec-%s","command":"/bin/zsh -lc '"'"'%s'"'"'","cwd":"%s","status":"%s","commandActions":[{"type":"unknown","command":"%s"}],"exitCode":%s}' "$turns" "$1" "$PWD" "$2" "$1" "$3"; }

while IFS= read -r line; do
  id=$(id_of "$line")
  case "$line" in
    *'"method":"initialize"'*)
      say "{\"id\":$id,\"result\":{\"platformFamily\":\"unix\",\"platformOs\":\"macos\"}}" ;;
    *'"method":"thread/start"'*)
      browser_of "$line"
      say "{\"id\":$id,\"result\":{\"thread\":{\"id\":\"$thread\"},\"model\":\"stand-in-model\"}}" ;;
    *'"method":"thread/resume"'*)
      browser_of "$line"
      thread=$(field threadId "$line")
      case "$thread" in
        archived-*)
          if [ -z "$brought_back" ]; then
            say "{\"id\":$id,\"error\":{\"code\":-32600,\"message\":\"session $thread is archived. Run \`codex unarchive $thread\` first.\"}}"
            continue
          fi ;;
      esac
      say "{\"id\":$id,\"result\":{\"thread\":{\"id\":\"$thread\"},\"model\":\"stand-in-model\"$(left)}}" ;;
    *'"method":"thread/unarchive"'*)
      brought_back=yes
      say "{\"id\":$id,\"result\":{}}" ;;
    *'"method":"thread/fork"'*)
      browser_of "$line"
      thread="branch-of-$(field threadId "$line")"
      # A copy that stops after a turn says so in its name, for the tests to see.
      through="$(field lastTurnId "$line")"
      [ -n "$through" ] && thread="$thread-through-$through"
      say "{\"id\":$id,\"result\":{\"thread\":{\"id\":\"$thread\"},\"model\":\"stand-in-model\"}}" ;;
    *'"method":"thread/compact/start"'*)
      # As Codex does it: answered with nothing, then a turn of its own that holds one item.
      turns=$((turns + 1))
      say "{\"id\":$id,\"result\":{}}"
      say "{\"method\":\"turn/started\",\"params\":{\"threadId\":\"$thread\",\"turn\":{\"id\":\"turn-$turns\",\"rootTurnId\":\"turn-$turns\",\"items\":[],\"status\":\"inProgress\",\"error\":null}}}"
      item completed "{\"type\":\"contextCompaction\",\"id\":\"compaction-$turns\"}"
      turn_ends completed null ;;
    *'"method":"turn/start"'*)
      turns=$((turns + 1))
      say "{\"id\":$id,\"result\":{\"turn\":{\"id\":\"turn-$turns\",\"items\":[],\"status\":\"inProgress\",\"error\":null}}}"
      say "{\"method\":\"turn/started\",\"params\":{\"threadId\":\"$thread\",\"turn\":{\"id\":\"turn-$turns\",\"items\":[],\"status\":\"inProgress\",\"error\":null}}}"
      item completed "{\"type\":\"userMessage\",\"id\":\"user-$turns\",\"clientId\":\"$(field clientUserMessageId "$line")\",\"content\":[]}"
      case "$line" in
        *'"collaborationMode":{"mode":"plan"'*) echo asked >> "$0.plans-$thread" ;;
        *'"collaborationMode":{"mode":"default"'*) rm -f "$0.plans-$thread" ;;
      esac
      if planning; then
        # Codex never gives two items one id: this one has the process in it, as the browser's steps do.
        read_it='{"type":"commandExecution","id":"read-'$$-$turns'","command":"/bin/zsh -lc '"'"'cat notes.txt'"'"'","cwd":"'$PWD'","status":"completed","commandActions":[{"type":"read","command":"cat notes.txt","name":"notes.txt","path":"'$PWD'/notes.txt"}],"exitCode":0}'
        item completed "$read_it"
        item started "{\"type\":\"plan\",\"id\":\"plan-$turns\",\"text\":\"\"}"
        say "{\"method\":\"item/plan/delta\",\"params\":{\"threadId\":\"$thread\",\"turnId\":\"turn-$turns\",\"itemId\":\"plan-$turns\",\"delta\":\"## Make\"}}"
        drafts=$(wc -l < "$0.plans-$thread" | tr -d ' ')
        item completed "{\"type\":\"plan\",\"id\":\"plan-$turns\",\"text\":\"## Make the folder, draft $drafts\\n\\n1. Run \`mkdir made-by-plan\`.\\n\"}"
        turn_ends completed null
        continue
      fi
      case "$line" in
        *'the plan'*)
          # Where Codex asks before anything that is not a plain read (Read only), it asks here too.
          if [ "$policy" = untrusted ]; then
            item started "$(command 'mkdir made-by-plan' inProgress null)"
            say "{\"id\":0,\"method\":\"item/commandExecution/requestApproval\",\"params\":{\"threadId\":\"$thread\",\"turnId\":\"turn-$turns\",\"itemId\":\"exec-$turns\",\"command\":\"/bin/zsh -lc 'mkdir made-by-plan'\",\"commandActions\":[{\"type\":\"unknown\",\"command\":\"mkdir made-by-plan\"}],\"availableDecisions\":[\"accept\",\"cancel\"]}}"
            IFS= read -r answer || exit 0
            say "{\"method\":\"serverRequest/resolved\",\"params\":{\"threadId\":\"$thread\",\"requestId\":0}}"
            case "$answer" in
              *'"decision":"decline"'*)
                item completed "$(command 'mkdir made-by-plan' declined null)"
                reply "Left it." a
                turn_ends completed null
                continue ;;
            esac
          fi
          mkdir -p made-by-plan
          item completed "$(command 'mkdir made-by-plan' completed 0)"
          reply "Made it as planned, in a $sandbox sandbox." a
          turn_ends completed null ;;
        *browser*)
          page='{"url":"http://127.0.0.1:1420/"}'
          mcp started nav browser_navigate inProgress "$page" null null
          if ! leave 0 browser_navigate "$page"; then
            mcp completed nav browser_navigate failed "$page" null "$refused"
            reply "Could not open it." a
            turn_ends completed null
            continue
          fi
          mcp completed nav browser_navigate completed "$page" "$(said 'Opened the page.')" null
          click='{"element":"Buy","target":"e2"}'
          mcp started click browser_click inProgress "$click" null null
          if ! leave 1 browser_click "$click"; then
            mcp completed click browser_click failed "$click" null "$refused"
            reply "Could not click it." a
            turn_ends completed null
            continue
          fi
          mcp completed click browser_click completed "$click" "$(said 'Clicked.')" null
          # A screenshot comes back as a link to the file the browser saved, and the picture.
          mcp started shot browser_take_screenshot inProgress '{"scale":"css"}' null null
          mcp completed shot browser_take_screenshot completed '{"scale":"css"}' "{\"content\":[{\"type\":\"text\",\"text\":\"### Result\\n- [Screenshot of viewport]($out/page-1.png)\"},{\"type\":\"image\",\"data\":\"$picture\",\"mimeType\":\"image/png\"}],\"structuredContent\":null,\"_meta\":null}" null
          # One the agent gave a file name is saved, and comes back as the link alone.
          if [ -n "$out" ]; then
            mkdir -p "$out/shots"
            printf '%s' "$picture" | base64 --decode > "$out/shots/home.png"
            named='{"filename":"shots/home.png"}'
            mcp started named browser_take_screenshot inProgress "$named" null null
            mcp completed named browser_take_screenshot completed "$named" "$(said "### Result\\n- [Screenshot of viewport]($out/shots/home.png)")" null
          fi
          reply "PELICAN" a
          turn_ends completed null ;;
        *approval*)
          item started "$(command 'mkdir made-by-ruddy' inProgress null)"
          say "{\"id\":0,\"method\":\"item/commandExecution/requestApproval\",\"params\":{\"threadId\":\"$thread\",\"turnId\":\"turn-$turns\",\"itemId\":\"exec-$turns\",\"command\":\"/bin/zsh -lc 'mkdir made-by-ruddy'\",\"commandActions\":[{\"type\":\"unknown\",\"command\":\"mkdir made-by-ruddy\"}],\"proposedExecpolicyAmendment\":[\"mkdir\",\"made-by-ruddy\"],\"availableDecisions\":[\"accept\",{\"acceptWithExecpolicyAmendment\":{\"execpolicy_amendment\":[\"mkdir\",\"made-by-ruddy\"]}},\"cancel\"]}}"
          IFS= read -r answer || exit 0
          say "{\"method\":\"serverRequest/resolved\",\"params\":{\"threadId\":\"$thread\",\"requestId\":0}}"
          case "$answer" in
            *'"decision":"decline"'*)
              item completed "$(command 'mkdir made-by-ruddy' declined null)"
              reply "Left it." a ;;
            *acceptWithExecpolicyAmendment*)
              mkdir -p made-by-ruddy
              item completed "$(command 'mkdir made-by-ruddy' completed 0)"
              reply "Made it, and kept the rule." a ;;
            *)
              mkdir -p made-by-ruddy
              item completed "$(command 'mkdir made-by-ruddy' completed 0)"
              reply "Made it." a ;;
          esac
          turn_ends completed null ;;
        *wait*)
          item started "$(command 'sleep 30' inProgress null)"
          while IFS= read -r more; do
            more_id=$(id_of "$more")
            case "$more" in
              *'"method":"turn/steer"'*)
                say "{\"id\":$more_id,\"result\":{\"turnId\":\"turn-$turns\"}}"
                item completed "{\"type\":\"userMessage\",\"id\":\"steered-$turns\",\"clientId\":\"$(field clientUserMessageId "$more")\",\"content\":[]}"
                item completed "$(command 'sleep 30' completed 0)"
                reply "DONE, and 42." a
                turn_ends completed null
                break ;;
              *'"method":"turn/interrupt"'*)
                say "{\"id\":$more_id,\"result\":{}}"
                turn_ends interrupted null
                break ;;
            esac
          done ;;
        *fall*)
          item started "$(command 'true' inProgress null)"
          echo "the stand-in fell over" >&2
          exit 3 ;;
        *)
          reply "pineapple" a
          turn_ends completed null ;;
      esac ;;
    *)
      # Anything else Ruddy asks gets an empty answer; what it only tells is let pass.
      [ -n "$id" ] && say "{\"id\":$id,\"result\":{}}" ;;
  esac
done
