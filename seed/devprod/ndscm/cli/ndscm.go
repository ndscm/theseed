package main

import (
	"fmt"
	"os"

	_ "github.com/ndscm/theseed/seed/devprod/ndscm/scm/git"
	_ "github.com/ndscm/theseed/seed/devprod/ndscm/secret/age"
	_ "github.com/ndscm/theseed/seed/devprod/ndscm/secret/keyctl"
	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/init/go/seedinit"
	"github.com/ndscm/theseed/seed/infra/log/go/seedlog"
)

func run() error {
	args, err := seedinit.Initialize(&seedinit.InitializeOptions{
		AnywhereFlag: true,
		UnknownFlag:  true,

		EnvPrefix: "ND_",

		SystemEnv:   "ndscm/ndscm.env",
		UserEnv:     "ndscm/ndscm.env",
		AncestorEnv: "ndscm.env",
	})
	if err != nil {
		return seederr.Wrap(err)
	}
	if len(args) < 1 {
		fmt.Printf("ndscm is not-distributed source code manager\n")
		return nil
	}
	command := args[0]
	switch command {
	case "amend":
		err := ndAmend(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "apply":
		err := ndApply(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "base":
		err := ndBase(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "bootstrap":
		err := ndBootstrap(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "build":
		err := ndBuild(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "change":
		err := ndChange(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "check":
		err := ndCheck(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "commit":
		err := ndCommit(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "complete":
		err := ndComplete(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "connect":
		err := ndConnect(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "continue":
		err := ndContinue(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "cut":
		err := ndCut(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "dev":
		err := ndDev(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "format":
		err := ndFormat(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "hook":
		err := ndHook(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "lock":
		err := ndLock(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "main":
		err := ndMain(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "melt":
		err := ndMelt(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "mergetool":
		err := ndMergetool(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "run":
		err := ndRun(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "secret":
		err := ndSecret(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "setup":
		err := ndSetup(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "shell":
		err := ndShell(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "split":
		err := ndSplit(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "submit":
		err := ndSubmit(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "sync":
		err := ndSync(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "test":
		err := ndTest(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "testable":
		err := ndTestable(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "ticket":
		err := ndTicket(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "tidy":
		err := ndTidy(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "uncut":
		err := ndUncut(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "user":
		err := ndUser(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	case "vendor":
		err := ndVendor(args[1:])
		if err != nil {
			return seederr.Wrap(err)
		}
	default:
		return seederr.WrapErrorf("unknown command %v", command)
	}
	return nil
}

func main() {
	err := run()
	if err != nil {
		seedlog.Errorf("%v", err)
		os.Exit(1)
	}
}
