package clientcore

import (
	"github.com/ndscm/theseed/seed/devprod/ndscm/scm"
	"github.com/ndscm/theseed/seed/infra/error/go/seederr"
)

type ClientCore struct {
	scmProvider scm.Provider
}

func (cc *ClientCore) Initialize() error {
	scmProvider, err := scm.InitializeDefaultProvider()
	if err != nil {
		return seederr.Wrap(err)
	}
	cc.scmProvider = scmProvider
	return nil
}

func (cc *ClientCore) CheckTestable(commit string) (bool, error) {
	return CheckTestable(cc.scmProvider, commit, nil)
}

func (cc *ClientCore) NdAmend(options NdAmendOptions) error {
	return NdAmend(cc.scmProvider, options)
}

func (cc *ClientCore) NdApply(options NdApplyOptions) error {
	return NdApply(cc.scmProvider, options)
}

func (cc *ClientCore) NdBase(options NdBaseOptions) error {
	return NdBase(cc.scmProvider, options)
}

func (cc *ClientCore) NdChange(options NdChangeOptions) error {
	return NdChange(cc.scmProvider, options)
}

func (cc *ClientCore) NdCommit(options NdCommitOptions) error {
	return NdCommit(cc.scmProvider, options)
}

func (cc *ClientCore) NdComplete(options NdCompleteOptions) error {
	return NdComplete(cc.scmProvider, options)
}

func (cc *ClientCore) NdConnect(options NdConnectOptions) error {
	return NdConnect(cc.scmProvider, options)
}

func (cc *ClientCore) NdContinue(options NdContinueOptions) error {
	return NdContinue(cc.scmProvider, options)
}

func (cc *ClientCore) NdCut(options NdCutOptions) error {
	return NdCut(cc.scmProvider, options)
}

func (cc *ClientCore) NdDev(options NdDevOptions) error {
	return NdDev(cc.scmProvider, options)
}

func (cc *ClientCore) NdMain(options NdMainOptions) error {
	return NdMain(cc.scmProvider, options)
}

func (cc *ClientCore) NdMelt(options NdMeltOptions) error {
	return NdMelt(cc.scmProvider, options)
}

func (cc *ClientCore) NdMergetool(options NdMergetoolOptions) error {
	return NdMergetool(cc.scmProvider, options)
}

func (cc *ClientCore) NdRun(options NdRunOptions) error {
	return NdRun(cc.scmProvider, options)
}

func (cc *ClientCore) NdSecret(options NdSecretOptions) error {
	return NdSecret(cc.scmProvider, options)
}

func (cc *ClientCore) NdSetup(options NdSetupOptions) error {
	return NdSetup(options)
}

func (cc *ClientCore) NdShell(options NdShellOptions) error {
	return NdShell(options)
}

func (cc *ClientCore) NdSplit(options NdSplitOptions) error {
	return NdSplit(cc.scmProvider, options)
}

func (cc *ClientCore) NdSubmit(options NdSubmitOptions) error {
	return NdSubmit(cc.scmProvider, options)
}

func (cc *ClientCore) NdSync(options NdSyncOptions) error {
	return NdSync(cc.scmProvider, options)
}

func (cc *ClientCore) NdTicket(options NdTicketOptions) error {
	return NdTicket(cc.scmProvider, options)
}

func (cc *ClientCore) NdUncut(options NdUncutOptions) error {
	return NdUncut(cc.scmProvider, options)
}

func (cc *ClientCore) NdUser(options NdUserOptions) error {
	return NdUser(options)
}
