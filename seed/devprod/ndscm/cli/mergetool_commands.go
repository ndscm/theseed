package main

import (
	"github.com/ndscm/theseed/seed/devprod/ndscm/clientcore"
	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
	"github.com/ndscm/theseed/seed/infra/flag/go/seedflag"
)

func parseNdMergetoolFlags(args []string) ([]string, error) {
	cf := seedflag.NewCommandFlags("nd-mergetool")
	cmdArgs, err := cf.Parse(args, &seedflag.ParseOptions{
		AnywhereFlag: true,
	})
	if err != nil {
		return nil, seederr.Wrap(err)
	}
	seedflag.Finalize(cmdArgs)
	return cmdArgs, nil
}

func ndMergetool(args []string) error {
	cmdArgs, err := parseNdMergetoolFlags(args)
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
	err = cc.NdMergetool(clientcore.NdMergetoolOptions{})
	if err != nil {
		return seederr.Wrap(err)
	}
	return nil
}
