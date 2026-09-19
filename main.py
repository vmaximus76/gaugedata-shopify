import argparse

from agent import Agent


def main() -> None:
    parser = argparse.ArgumentParser(description="Run the GaugeData agent scaffold.")
    parser.add_argument(
        "--prompt",
        default="Inspect the repository and outline the next steps.",
        help="Prompt to send to the agent.",
    )
    args = parser.parse_args()

    agent = Agent()
    agent.run(args.prompt)


if __name__ == "__main__":
    main()
