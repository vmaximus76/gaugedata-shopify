from __future__ import annotations

from dataclasses import dataclass
from typing import Optional


@dataclass
class AgentConfig:
    name: str = "GaugeData Agent"
    role: str = "Local automation assistant"
    system_prompt: str = (
        "You are a focused software assistant. Keep responses short, practical, "
        "and action-oriented."
    )


class Agent:
    def __init__(self, config: Optional[AgentConfig] = None):
        self.config = config or AgentConfig()

    def respond(self, prompt: str) -> str:
        normalized = (prompt or "").strip()
        if not normalized:
            return "No prompt was provided. Please give the agent an instruction."

        return (
            f"[{self.config.name}]\n"
            f"Role: {self.config.role}\n"
            f"Prompt: {normalized}\n\n"
            f"Suggested next step: break the task into the smallest actionable steps, "
            f"then execute them one by one with verification after each change."
        )

    def run(self, prompt: str) -> None:
        print(self.respond(prompt))


if __name__ == "__main__":
    Agent().run("Inspect the repository and outline the next steps.")
