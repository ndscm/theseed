package main

import (
	"github.com/ndscm/theseed/seed/devprod/ndscm/clientcore"
	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/flag/go/seedflag"
)

type ndMergetoolFlags struct {
	cont *seedflag.StringFlag
}

func parseNdMergetoolFlags(args []string) (ndMergetoolFlags, []string, error) {
	cf := seedflag.NewCommandFlags("nd-mergetool")
	cmdFlags := ndMergetoolFlags{}
	cmdFlags.cont = cf.DefineString("continue", "auto", "Whether to continue a stopped operation: auto (run git <operation> --continue once every conflict is resolved), or never")
	cmdArgs, err := cf.Parse(args, &seedflag.ParseOptions{
		AnywhereFlag: true,
	})
	if err != nil {
		return cmdFlags, nil, seederr.Wrap(err)
	}
	seedflag.Finalize(cmdArgs)
	return cmdFlags, cmdArgs, nil
}

func ndMergetool(args []string) error {
	cmdFlags, cmdArgs, err := parseNdMergetoolFlags(args)
	if err != nil {
		return seederr.Wrap(err)
	}
	if len(cmdArgs) != 0 {
		return seederr.WrapErrorf("nd-mergetool usage: nd mergetool")
	}
	cc := &clientcore.ClientCore{}
	err = cc.Initialize()
	if err != nil {
		return seederr.Wrap(err)
	}
	err = cc.NdMergetool(clientcore.NdMergetoolOptions{
		Cont: cmdFlags.cont.Get(),
	})
	if err != nil {
		return seederr.Wrap(err)
	}
	return nil
}
